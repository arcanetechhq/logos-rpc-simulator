use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use reqwest::{
    StatusCode,
    blocking::{Client, Response},
    header,
};
use serde_json::{Value, json};

const BINARY: &str = env!("CARGO_BIN_EXE_logos-rpc-simulator");
const INFO: &str = "/cryptarchia/info";
const HEADERS: &str = "/cryptarchia/headers";
const STATE: &str = "/__sim/state";
const REORG: &str = "scenarios/reorg-v1.json";
const RECOVERY: &str = "scenarios/rpc-recovery-v1.json";
const CAPTURES: &str = "fixtures/bedrock/0.4.2";

struct Server {
    child: Child,
    _directory: tempfile::TempDir,
    url: String,
    client: Client,
}

impl Server {
    fn start(path: impl AsRef<Path>) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let ready = directory.path().join("ready.json");
        let child = Command::new(BINARY)
            .arg("serve")
            .arg(path.as_ref())
            .args(["--listen", "127.0.0.1:0", "--ready-file"])
            .arg(&ready)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut server = Self {
            child,
            _directory: directory,
            url: String::new(),
            client: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap(),
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready.exists() {
            assert!(
                server.child.try_wait().unwrap().is_none(),
                "server exited before readiness"
            );
            assert!(Instant::now() < deadline, "server never published its URL");
            thread::sleep(Duration::from_millis(10));
        }
        server.url = read_json(ready)["base_url"].as_str().unwrap().to_owned();
        server
    }

    fn get(&self, path: &str) -> Response {
        self.client
            .get(format!("{}{path}", self.url))
            .send()
            .unwrap()
    }

    fn json(&self, path: &str) -> Value {
        self.get(path).error_for_status().unwrap().json().unwrap()
    }

    fn advance(&self, from: &str, to: &str) -> Response {
        self.client
            .post(format!("{}/__sim/advance", self.url))
            .json(&json!({ "from": from, "to": to }))
            .send()
            .unwrap()
    }

    fn count(&self, stage: &str, route: &str, outcome: &str) -> u64 {
        self.json(STATE)["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| {
                entry["stage"] == stage && entry["route"] == route && entry["outcome"] == outcome
            })
            .and_then(|entry| entry["count"].as_u64())
            .unwrap_or(0)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_json(path: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn capture(name: &str) -> PathBuf {
    Path::new(CAPTURES).join(name)
}

fn block_id(block: &str) -> String {
    read_json(format!("scenarios/reorg-v1/blocks/{block}.json"))["header"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn block_path(id: &str) -> String {
    format!("/cryptarchia/blocks/{id}")
}

#[test]
fn reorg_progress_is_explicit_and_storage_is_independent_of_canonicality() {
    let server = Server::start(REORG);
    let c = block_id("c");
    let a = block_id("a");
    let b1 = block_id("b1");
    let b2 = block_id("b2");
    let b3 = block_id("b3");

    assert_eq!(server.json(HEADERS), json!([c]));
    let skipped = server.advance("baseline", "reorg");
    assert_eq!(skipped.status(), StatusCode::CONFLICT);
    assert_eq!(server.json(STATE)["stage"], "baseline");

    assert_eq!(
        server.advance("baseline", "provisional").status(),
        StatusCode::OK
    );
    assert_eq!(
        server.advance("baseline", "provisional").status(),
        StatusCode::OK
    );
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                assert_eq!(server.json(HEADERS), json!([a, c]));
                assert_eq!(server.json(INFO)["cryptarchia_info"]["lib"], c);
            });
        }
    });
    assert_eq!(
        server.json(STATE)["expected_records"]["A"]["status"],
        "provisional"
    );
    assert_eq!(
        server.count("provisional", "GET /cryptarchia/info", "ok"),
        8
    );

    let a_before = server.get(&block_path(&a)).bytes().unwrap();
    assert_eq!(
        server.advance("provisional", "reorg").status(),
        StatusCode::OK
    );
    assert_eq!(server.json(HEADERS), json!([b2, b1, c]));
    assert_eq!(server.get(&block_path(&a)).bytes().unwrap(), a_before);
    assert_eq!(
        server.json(&format!("{HEADERS}?from={a}&to={c}")),
        json!([a, c])
    );
    assert_eq!(
        server.json(STATE)["expected_records"]["A"]["status"],
        "absent"
    );

    assert_eq!(
        server.advance("reorg", "finalized").status(),
        StatusCode::OK
    );
    assert_eq!(server.json(HEADERS), json!([b3, b2, b1]));
    assert_eq!(
        server.json(&format!("{HEADERS}?to={c}")),
        json!([b3, b2, b1, c])
    );
    assert_eq!(server.json(INFO)["cryptarchia_info"]["lib"], b1);
    assert_eq!(
        server.json(STATE)["expected_records"]["B1"]["status"],
        "finalized"
    );
    assert_eq!(server.get(&block_path(&a)).status(), StatusCode::NOT_FOUND);
    assert_eq!(
        server.count("finalized", "GET /cryptarchia/blocks/{id}", "not_found"),
        1
    );
    assert!(server.json(STATE)["next_stage"].is_null());
}

#[test]
fn http_response_shapes_match_the_recorded_bedrock_release() {
    let server = Server::start(REORG);
    let c = block_id("c");
    let missing = "00".repeat(32);
    let version = server.get("/version");
    assert_eq!(version.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(
        version.bytes().unwrap().as_ref(),
        fs::read(capture("version.json")).unwrap()
    );
    let mut chain_id = read_json(capture("chain-id.json"));
    chain_id["chain_id"] = json!("sim-reorg");
    assert_eq!(server.json("/chain/id"), chain_id);

    let mut info = read_json(capture("info.json"));
    info["cryptarchia_info"]["tip"] = json!(c);
    info["cryptarchia_info"]["lib"] = json!(c);
    info["cryptarchia_info"]["slot"] = json!(100);
    info["cryptarchia_info"]["lib_slot"] = json!(100);
    info["cryptarchia_info"]["height"] = json!(10);
    assert_eq!(server.json(INFO), info);
    let captured_headers = read_json(capture("headers.json"));
    assert!(
        captured_headers
            .as_array()
            .unwrap()
            .iter()
            .all(Value::is_string)
    );
    assert_eq!(server.json(HEADERS), json!([c]));

    let mut tip = read_json(capture("tip.json"));
    tip["header"]["id"] = json!(c);
    tip["header"]["parent_block"] = json!(c);
    tip["header"]["slot"] = json!(100);
    tip["header"]["body_root"] = json!(missing);
    assert_eq!(server.json(&block_path(&format!("0x{c}"))), tip);

    let absent = server.get(&block_path(&missing));
    assert_eq!(absent.status(), StatusCode::NOT_FOUND);
    assert_eq!(absent.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(
        absent.json::<Value>().unwrap(),
        read_json(capture("missing.json"))
    );
    let no_parent = server.get(&format!("{HEADERS}?from={missing}&to={c}"));
    assert_eq!(no_parent.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        no_parent.json::<Value>().unwrap(),
        read_json(capture("unknown-from.json"))
    );
    assert_eq!(
        server.json(&format!("{HEADERS}?from={missing}&to={missing}")),
        json!([missing])
    );

    for (path, file) in [
        ("/cryptarchia/blocks/xyz", "invalid.txt"),
        ("/cryptarchia/headers?from=bad", "bad-query.txt"),
    ] {
        let malformed = server.get(path);
        assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            malformed.headers()[header::CONTENT_TYPE],
            "text/plain; charset=utf-8"
        );
        assert_eq!(
            malformed.text().unwrap(),
            fs::read_to_string(capture(file)).unwrap()
        );
    }

    let unsupported = server.get("/missing-route");
    assert_eq!(unsupported.status(), StatusCode::NOT_FOUND);
    assert!(unsupported.bytes().unwrap().is_empty());
    let unsupported_method = server
        .client
        .post(format!("{}{INFO}", server.url))
        .send()
        .unwrap();
    assert_eq!(unsupported_method.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(unsupported_method.headers()[header::ALLOW], "GET,HEAD");
    assert!(unsupported_method.bytes().unwrap().is_empty());
    assert_eq!(
        server.count("baseline", "GET /missing-route", "unsupported"),
        1
    );
    assert_eq!(
        server.count("baseline", "POST /cryptarchia/info", "unsupported"),
        1
    );
}

#[test]
fn fault_stays_active_until_the_test_explicitly_recovers() {
    let server = Server::start(RECOVERY);
    let initial = server.json(INFO);
    assert_eq!(
        server.advance("healthy", "unavailable").status(),
        StatusCode::OK
    );
    for _ in 0..3 {
        let fault = server.get(INFO);
        assert_eq!(fault.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            fault.json::<Value>().unwrap(),
            json!({"code":500,"message":"Internal server error"})
        );
    }
    assert_eq!(
        server.get("/cryptarchia/not-implemented").status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server.count("unavailable", "GET /cryptarchia/info", "injected_fault"),
        3
    );
    assert_eq!(
        server.count(
            "unavailable",
            "GET /cryptarchia/not-implemented",
            "unsupported"
        ),
        1
    );
    assert_eq!(
        server.advance("unavailable", "recovered").status(),
        StatusCode::OK
    );
    assert_eq!(server.json(INFO), initial);
}

#[test]
fn validate_rejects_rollback_of_an_already_finalized_block() {
    for scenario in [REORG, RECOVERY] {
        assert!(
            Command::new(BINARY)
                .args(["validate", scenario])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let mut invalid = read_json(REORG);
    use_absolute_fixture_paths(&mut invalid);
    let stages = invalid["stages"].as_array_mut().unwrap();
    let mut rollback = stages[1].clone();
    rollback["id"] = json!("rollback_finalized");
    stages.push(rollback);

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("invalid.json");
    fs::write(&path, serde_json::to_vec(&invalid).unwrap()).unwrap();
    let output = Command::new(BINARY)
        .arg("validate")
        .arg(path)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("previous LIB must remain"));
}

#[test]
fn an_in_flight_request_keeps_the_stage_it_started_in() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("delay.json");
    let mut scenario = read_json(REORG);
    use_absolute_fixture_paths(&mut scenario);
    scenario["stages"][0]["faults"] = json!({"GET /cryptarchia/headers":{"delay_ms":1000}});
    fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();

    let server = Server::start(path);
    thread::scope(|scope| {
        let delayed = scope.spawn(|| server.json(HEADERS));
        let deadline = Instant::now() + Duration::from_secs(3);
        while server.count("baseline", "GET /cryptarchia/headers", "injected_fault") == 0 {
            assert!(
                Instant::now() < deadline,
                "delayed request never reached server"
            );
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!delayed.is_finished());
        assert_eq!(
            server.advance("baseline", "provisional").status(),
            StatusCode::OK
        );
        assert_eq!(server.json(HEADERS), json!([block_id("a"), block_id("c")]));
        assert_eq!(delayed.join().unwrap(), json!([block_id("c")]));
    });
}

#[test]
fn headers_stop_after_512_ids_even_when_the_ancestor_is_farther_away() {
    let directory = tempfile::tempdir().unwrap();
    let mut scenario = read_json(RECOVERY);
    let mut blocks = serde_json::Map::new();
    let mut body = read_json(capture("tip.json"));
    for index in 0usize..=513 {
        let id = format!("{index:064x}");
        let previous = index.saturating_sub(1);
        body["header"]["id"] = json!(id);
        body["header"]["parent_block"] = json!(format!("{previous:064x}"));
        body["header"]["slot"] = json!(index);
        let file = format!("{index}.json");
        fs::write(
            directory.path().join(&file),
            serde_json::to_vec(&body).unwrap(),
        )
        .unwrap();
        let parent = (index > 0).then(|| previous.to_string());
        blocks.insert(index.to_string(), json!({ "parent": parent, "body": file }));
    }
    scenario["blocks"] = Value::Object(blocks);
    scenario["stages"] = json!([{"id":"long","tip":"513","lib":"0","stored":["513"]}]);
    let path = directory.path().join("scenario.json");
    fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();

    let server = Server::start(path);
    let ids = server.json(HEADERS);
    let ids = ids.as_array().unwrap();
    assert_eq!(ids.len(), 512);
    assert_eq!(ids.first().unwrap(), &json!(format!("{:064x}", 513)));
    assert_eq!(ids.last().unwrap(), &json!(format!("{:064x}", 2)));
}

fn use_absolute_fixture_paths(scenario: &mut Value) {
    let blocks = scenario["blocks"].as_object_mut().unwrap();
    for block in blocks.values_mut() {
        let relative = block["body"].as_str().unwrap();
        block["body"] = json!(
            Path::new("scenarios")
                .join(relative)
                .canonicalize()
                .unwrap()
        );
    }
}
