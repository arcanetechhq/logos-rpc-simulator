# Add a scenario

A scenario is a JSON manifest with block response files. A scenario using the
existing [RPC surface](../README.md#http-surface) can be added as data files.

## Start with two stages

Save this as `scenarios/info-outage.json`. It reuses the anchor fixture from the
reorg example and injects an HTTP 500 during the second stage.

```json
{
  "schema_version": 1,
  "bedrock_commit": "db43fdf417706816338b661916cb9a30507259bf",
  "chain_id": "sim-info-outage",
  "anchor_height": 10,
  "blocks": {
    "C": {"parent": null, "body": "reorg-v1/blocks/c.json"}
  },
  "stages": [
    {"id": "ready", "tip": "C", "lib": "C", "stored": ["C"]},
    {
      "id": "outage",
      "tip": "C",
      "lib": "C",
      "stored": ["C"],
      "faults": {
        "GET /cryptarchia/info": {
          "status": 500,
          "body": {"code": 500, "message": "Internal server error"}
        }
      }
    }
  ]
}
```

Build and validate it:

```sh
cargo build --locked
target/debug/logos-rpc-simulator validate scenarios/info-outage.json
target/debug/logos-rpc-simulator serve scenarios/info-outage.json
```

In a separate terminal, advance from `ready` to `outage` and observe the
configured response:

```sh
base=http://127.0.0.1:8787
curl -fsS "$base/__sim/advance" -H 'Content-Type: application/json' \
  -d '{"from":"ready","to":"outage"}'
curl -i "$base/cryptarchia/info"
```

See [RPC recovery](../scenarios/rpc-recovery-v1.json) for the third stage that
returns the endpoint to normal. Its client should recover through the usual
retry path.

## Model a branch change

The [reorg manifest](../scenarios/reorg-v1.json) has two branches above a common
anchor. Use the following fields when defining a similar case.

| Field | Meaning |
| --- | --- |
| `schema_version`, `bedrock_commit` | Version 1 uses the Bedrock 0.4.2 commit shown above. |
| `chain_id`, `anchor_height` | Chain name returned by `/chain/id` and starting height for the graph. |
| `blocks` | One entry per fixture alias. Give the anchor `parent: null`. Each descendant names its parent and has a later slot. |
| `body` | Path to the JSON block response, relative to the manifest. The response header supplies the actual block ID and slot. |
| `record_op` | Optional zero-based transaction and operation indices that identify a record for assertions. |
| `stages` | Ordered snapshots, each with an ID, tip, LIB and list of stored block bodies. The first snapshot is active at launch. |
| `stored` | A block body remains readable by ID while it is listed here, including after it leaves the accepted branch. |
| `expect` | Optional expected record states keyed by fixture alias. Values are `absent`, `provisional` and `finalized`. The controller can read the expectation from `/__sim/state` and compare it with its application's output. |
| `faults` | Optional rules keyed by GET route template. A rule specifies `delay_ms` or a status between 400 and 599 with an optional Bedrock error body. It applies until the next stage. |

Advance through `POST /__sim/advance` once the client has observed the current
stage. A repeat of the immediately preceding transition is idempotent. Use a
fresh process to reset the run.

When reporting an RPC mismatch, include the [captured response shape](../fixtures/bedrock/0.4.2/README.md)
and the actual Bedrock version. Keep cryptographic test vectors in their
original format and identify synthetic blocks as fixtures.
