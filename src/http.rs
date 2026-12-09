use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{MatchedPath, Path, Query, Request, State},
    http::{Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    bedrock::{self, HeaderId},
    scenario::{ErrorBody, Fault, Scenario},
};

const CONTROL: &str = "/__sim";

struct Run {
    scenario: Scenario,
    progress: Mutex<Progress>,
}

#[derive(Default)]
struct Progress {
    stage: usize,
    requests: BTreeMap<(usize, String, &'static str), u64>,
}

#[derive(Clone, Copy)]
struct Snapshot(usize);

#[derive(Serialize)]
struct RequestCount<'a> {
    stage: &'a str,
    route: &'a str,
    outcome: &'static str,
    count: u64,
}

pub fn router(scenario: Scenario) -> Router {
    let run = Arc::new(Run {
        scenario,
        progress: Mutex::default(),
    });
    Router::new()
        .route(bedrock::INFO, get(info))
        .route(bedrock::HEADERS, get(headers))
        .route(bedrock::BLOCK, get(block))
        .route(bedrock::VERSION, get(version))
        .route(bedrock::CHAIN_ID, get(chain_id))
        .route("/__sim/state", get(state))
        .route("/__sim/advance", post(advance))
        .layer(middleware::from_fn_with_state(run.clone(), observe_rpc))
        .with_state(run)
}

async fn observe_rpc(State(run): State<Arc<Run>>, mut request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if path == CONTROL || path.starts_with("/__sim/") {
        return next.run(request).await;
    }

    let matched_path = request
        .extensions()
        .get::<MatchedPath>()
        .map(MatchedPath::as_str);
    let method = request.method();
    let is_head = *method == Method::HEAD;
    let route = format!("{method} {}", matched_path.unwrap_or(path));
    let is_supported = matched_path.is_some_and(|path| bedrock::READ_PATHS.contains(&path))
        && (*method == Method::GET || is_head);
    let index = run.progress.lock().expect("progress lock poisoned").stage;
    let fault = matched_path.filter(|_| is_supported).and_then(|path| {
        run.scenario.stages[index]
            .faults
            .get(&format!("GET {path}"))
    });

    request.extensions_mut().insert(Snapshot(index));
    if let Some(fault) = fault {
        // Record the fault before waiting so canceled client requests remain visible.
        run.count(index, route, "injected_fault");
        let mut response = match fault {
            Fault::Delay { delay_ms } => {
                tokio::time::sleep(Duration::from_millis(*delay_ms)).await;
                return next.run(request).await;
            }
            Fault::Error { status, body } => {
                let status = StatusCode::from_u16(*status).expect("validated fault status");
                match body {
                    Some(body) => (status, Json(body)).into_response(),
                    None => status.into_response(),
                }
            }
        };
        if is_head {
            *response.body_mut() = Body::empty();
        }
        return response;
    }

    let response = next.run(request).await;
    let outcome = if !is_supported {
        "unsupported"
    } else {
        match response.status() {
            StatusCode::NOT_FOUND => "not_found",
            status if status.is_client_error() => "invalid_request",
            status if status.is_server_error() => "node_error",
            _ => "ok",
        }
    };
    run.count(index, route, outcome);
    response
}

impl Run {
    fn count(&self, index: usize, route: String, outcome: &'static str) {
        let mut progress = self.progress.lock().expect("progress lock poisoned");
        *progress
            .requests
            .entry((index, route, outcome))
            .or_default() += 1;
    }
}

async fn state(State(run): State<Arc<Run>>) -> impl IntoResponse {
    let progress = run.progress.lock().expect("progress lock poisoned");
    let stage = &run.scenario.stages[progress.stage];
    let next = run.scenario.stages.get(progress.stage + 1);
    let requests: Vec<_> = progress
        .requests
        .iter()
        .map(|((index, route, outcome), count)| RequestCount {
            stage: &run.scenario.stages[*index].name,
            route,
            outcome,
            count: *count,
        })
        .collect();

    Json(json!({
        "stage": stage.name,
        "next_stage": next.map(|stage| &stage.name),
        "expected_records": stage.expected_records,
        "requests": requests
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Advance {
    from: String,
    to: String,
}

async fn advance(State(run): State<Arc<Run>>, Json(edge): Json<Advance>) -> Response {
    let mut progress = run.progress.lock().expect("progress lock poisoned");
    let stages = &run.scenario.stages;
    let current = &stages[progress.stage].name;
    let next = stages.get(progress.stage + 1);
    let previous = progress
        .stage
        .checked_sub(1)
        .map(|index| &stages[index].name);

    if current == &edge.from && next.is_some_and(|stage| stage.name == edge.to) {
        progress.stage += 1;
        return Json(json!({ "stage": edge.to })).into_response();
    }
    if current == &edge.to && previous == Some(&edge.from) {
        return Json(json!({ "stage": current })).into_response();
    }

    (
        StatusCode::CONFLICT,
        Json(json!({
            "error": "transition does not match the next stage",
            "stage": current,
            "next_stage": next.map(|stage| &stage.name),
        })),
    )
        .into_response()
}

async fn info(
    State(run): State<Arc<Run>>,
    Extension(Snapshot(index)): Extension<Snapshot>,
) -> impl IntoResponse {
    let stage = &run.scenario.stages[index];
    let tip = &run.scenario.blocks[&stage.tip];
    let lib = &run.scenario.blocks[&stage.lib];
    Json(json!({
        "cryptarchia_info": {
            "lib": stage.lib,
            "lib_slot": lib.slot,
            "tip": stage.tip,
            "slot": tip.slot,
            "height": tip.height,
            "state": "Online",
        },
        "phase": "Following",
    }))
}

#[derive(Deserialize)]
struct HeadersQuery {
    from: Option<HeaderId>,
    to: Option<HeaderId>,
}

async fn headers(
    State(run): State<Arc<Run>>,
    Extension(Snapshot(index)): Extension<Snapshot>,
    Query(query): Query<HeadersQuery>,
) -> Response {
    let stage = &run.scenario.stages[index];
    let mut current = query.from.unwrap_or(stage.tip);
    let end = query.to.unwrap_or(stage.lib);

    let mut ids = Vec::new();
    loop {
        ids.push(current);
        if current == end || ids.len() == bedrock::HEADERS_LIMIT {
            return Json(ids).into_response();
        }
        let parent = run
            .scenario
            .blocks
            .get(&current)
            .filter(|_| stage.canonical.contains(&current) || stage.stored.contains(&current))
            .map(|block| block.parent)
            .filter(|id| *id != current && run.scenario.blocks.contains_key(id));
        let Some(parent) = parent else {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!(
                    "Unexpected Error: Error while fetching block IDs: Parent header ID not found for child=0x{current}"
                ),
            );
        };
        current = parent;
    }
}

async fn block(
    State(run): State<Arc<Run>>,
    Extension(Snapshot(index)): Extension<Snapshot>,
    Path(raw_id): Path<String>,
) -> Response {
    let id = match raw_id.parse::<HeaderId>() {
        Ok(id) => id,
        Err(cause) => {
            return (
                StatusCode::BAD_REQUEST,
                format!("Invalid URL: Cannot parse `id` with value `{raw_id}`: {cause}"),
            )
                .into_response();
        }
    };
    if run.scenario.stages[index].stored.contains(&id) {
        return (
            [(header::CONTENT_TYPE, "application/json")],
            run.scenario.blocks[&id].wire.clone(),
        )
            .into_response();
    }
    error(StatusCode::NOT_FOUND, "Not found".into())
}

async fn version() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/json")],
        bedrock::VERSION_JSON,
    )
}

async fn chain_id(State(run): State<Arc<Run>>) -> impl IntoResponse {
    Json(json!({ "chain_id": run.scenario.chain_id }))
}

fn error(status: StatusCode, message: String) -> Response {
    (
        status,
        Json(ErrorBody {
            code: status.as_u16(),
            message,
        }),
    )
        .into_response()
}
