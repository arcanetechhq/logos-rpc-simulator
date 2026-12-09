# Logos RPC Simulator

Run a deterministic Bedrock HTTP endpoint for a Logos indexer, wallet, explorer,
or bridge test. Point the client's normal Bedrock URL setting at the simulator.
The sim listens on `127.0.0.1:8787` by default and starts at the first stage of
the selected scenario.

[CI runs](https://github.com/arcanetechhq/logos-rpc-simulator/actions/workflows/ci.yml) ·
[Downloads](https://github.com/arcanetechhq/logos-rpc-simulator/releases/latest) ·
[Add a scenario](docs/scenarios.md) ·
[Contribute](CONTRIBUTING.md)

## Run the reorg demo

From a fresh checkout with Rust 1.88+ and Node.js 20+:

```sh
cargo build --locked && node examples/reorg-demo.mjs
```

The demo starts the simulator on a free port and a separate reference indexer
against that URL. It checks the index after each stage. The old record is
rolled back while the old block is still readable by ID. The competing record
finalizes once and stays unchanged on repeated reads.

![Terminal recording showing rollback, the retained old block, and finalization](docs/assets/reorg-demo.gif)

[Raw terminal recording](docs/assets/reorg-demo.cast) ·
[Reference indexer](examples/reorg-indexer.mjs) ·
[CI workflow](.github/workflows/ci.yml)

CI uploads `reorg-report.json` with the simulator and Bedrock versions,
scenario hash, each observed index snapshot, and RPC diagnostics. Set
`LOGOS_REORG_REPORT` to save the same report locally.

## Install a release

Download the matching archive and `SHA256SUMS` from
[Releases](https://github.com/arcanetechhq/logos-rpc-simulator/releases/latest).
The published builds target Linux x86-64 and macOS arm64. Set `archive` to
the file you downloaded. For example, on Linux x86-64:

```sh
archive=logos-rpc-simulator-v0.1.0-linux-x86_64.tar.gz
awk -v asset="$archive" '$2 == asset' SHA256SUMS | shasum -a 256 -c -
tar -xzf "$archive"
cd "${archive%.tar.gz}"
./logos-rpc-simulator serve scenarios/reorg-v1.json
```

Use `node examples/reorg-demo.mjs ./logos-rpc-simulator` to run the full demo
with the packaged binary and scenarios.

## Run the API manually

Requires Rust 1.88 or later.

```sh
cargo build --locked
target/debug/logos-rpc-simulator validate scenarios/reorg-v1.json
target/debug/logos-rpc-simulator serve scenarios/reorg-v1.json
```

In another terminal, start the client with `http://127.0.0.1:8787` as its
Bedrock base URL. Inspect consensus state and publish the first branch:

```sh
base=http://127.0.0.1:8787
curl --fail-with-body "$base/cryptarchia/info"
curl --fail-with-body "$base/__sim/advance" \
  -H 'Content-Type: application/json' \
  -d '{"from":"baseline","to":"provisional"}'
curl --fail-with-body "$base/__sim/state"
```

After observing the provisional record in your client, send
`{"from":"provisional","to":"reorg"}`, then
`{"from":"reorg","to":"finalized"}` after observing the rollback. Start a new
process to reset the scenario. The bundled recovery scenario uses
`healthy → unavailable → recovered` and returns an HTTP 500 from
`/cryptarchia/info` throughout `unavailable`.

## Integration tests and team environments

Start one simulator process per integration test or CI job. Ask the OS for an
available port with `--listen 127.0.0.1:0`. Pass `--ready-file` a fresh path
in the job's temporary directory. Once validation and binding succeed, the
process atomically publishes a JSON object containing `base_url` and `stage`
to that path. It also writes the same object to standard output.

Each job starts its usual client against `base_url`, explicitly advances the
scenario and waits for the expected application state after each change. Save
`GET /__sim/state` on failure to see stage-specific request counts. The same
binary can run next to an application in a private Docker Compose network
using `--listen 0.0.0.0:8787`. Other services use the simulator's service
hostname. Any caller who can reach the management endpoint can advance the
run.

## HTTP surface

The read-only profile targets Logos Blockchain Node 0.4.2, commit
`db43fdf417706816338b661916cb9a30507259bf`.

| Endpoint | Response |
| --- | --- |
| `GET /version` | Build metadata for the recorded Bedrock profile |
| `GET /chain/id` | Scenario chain ID |
| `GET /cryptarchia/info` | Current tip and latest immutable block (LIB) |
| `GET /cryptarchia/headers?from=…&to=…` | Ancestor IDs from descendant to ancestor, defaulting to tip and LIB |
| `GET /cryptarchia/blocks/{id}` | Stored block body, including an orphan when the scenario retains it |
| `GET /__sim/state` | Current and next stages, expected records, and request counts |
| `POST /__sim/advance` | Move from the current stage to the next one |

The scenario is synthetic and intended for clients that consume the HTTP API.
The pinned node samples were captured separately for wire compatibility.
See [requirements and scenario format (Russian)](docs/requirements.md) and
[Bedrock response samples](fixtures/bedrock/0.4.2/README.md).

Run `cargo test --locked` to exercise the actual binary and its HTTP handlers.
