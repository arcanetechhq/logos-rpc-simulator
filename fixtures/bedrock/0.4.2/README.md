# Bedrock 0.4.2 HTTP samples

These response bodies came from the official macOS arm64 release of
`logos-blockchain-node` 0.4.2, commit
`db43fdf417706816338b661916cb9a30507259bf`, running with the upstream standalone
deployment and node config. The SHA-256 of the release archive was
`b2a2249994133fdd390c3fd4654fadf4aba79a0a3ea8485551474b7fe5131283`.

| File | Request | Status | Content-Type |
| --- | --- | --- | --- |
| `version.json` | `GET /version` | 200 | `application/json` |
| `chain-id.json` | `GET /chain/id` | 200 | `application/json` |
| `info.json` | `GET /cryptarchia/info` | 200 | `application/json` |
| `headers.json` | `GET /cryptarchia/headers` | 200 | `application/json` |
| `tip.json` | `GET /cryptarchia/blocks/{tip}` | 200 | `application/json` |
| `missing.json` | block lookup with a 32-byte zero ID | 404 | `application/json` |
| `unknown-from.json` | header walk with a 32-byte zero descendant and a known ancestor | 500 | `application/json` |
| `invalid.txt` | `GET /cryptarchia/blocks/xyz` | 400 | `text/plain; charset=utf-8` |
| `bad-query.txt` | `GET /cryptarchia/headers?from=bad` | 400 | `text/plain; charset=utf-8` |

The release also returned an empty 404 for unknown paths and an empty 405
with `Allow: GET,HEAD` for POST to `/cryptarchia/info`. An explicit
`from=to` returned one ID even for an unknown ID. The simulator tests compare
these behaviors and the captured response shapes. The reorg scenario uses
synthetic branch IDs, records, and consensus state.

[Release 0.4.2](https://github.com/logos-blockchain/logos-blockchain/releases/tag/0.4.2)
