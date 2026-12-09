# Bedrock compatibility

| Simulator release | Recorded Bedrock profile | Scenario schema | Released platforms |
| --- | --- | --- | --- |
| [v0.1.0](https://github.com/arcanetechhq/logos-rpc-simulator/releases/tag/v0.1.0) | [Logos Blockchain Node 0.4.2](https://github.com/logos-blockchain/logos-blockchain/releases/tag/0.4.2), commit `db43fdf417706816338b661916cb9a30507259bf` | `1` | Linux x86-64 (Ubuntu 22.04), macOS 15 arm64 |

The profile covers the [read-only HTTP routes](usage.md#http-surface) for version,
chain ID, consensus info, headers, and blocks by ID. It includes a separate
simulator control API. A scenario declares its target Bedrock commit in
`bedrock_commit`; the simulator checks it at load time. Use the release tag
when pinning the simulator in another project's CI.

## What CI checks

- HTTP integration tests compare the simulator's response shapes and error
  behavior with [responses captured from a standalone Bedrock node](../fixtures/bedrock/0.4.2/README.md).
  The captures record the binary version, asset checksum, and deployment setup.
- The reference indexer reads the synthetic reorg scenario over HTTP. CI checks
  canonical history, rollback of the old record, finalization of the new
  record, and the old block's availability by ID before and after pruning.
- Release builds validate the bundled manifests and run that example from the
  unpacked archives on both published platforms.

Recorded fixtures cover the wire contract. Scenario stages supply the tip and
LIB for application tests. Cryptographic verification of Bedrock finality is
outside this profile's coverage.

## Check a new Bedrock version

1. Start the exact upstream build with its matching standalone configuration.
   Record `GET /version`, the commit, the binary archive's SHA-256, and the
   configuration used for capture.
2. Capture the request, status, `Content-Type`, and body for the supported
   routes. Compare consensus info, header ordering and bounds, lookup by ID,
   and the malformed and missing-ID responses. Use real chain values for
   captures and split assertions about response shape from dynamic fields.
3. For an observed difference, open a [Bedrock mismatch](https://github.com/arcanetechhq/logos-rpc-simulator/issues/new?template=bedrock-mismatch.yml)
   with the old and new inputs or outputs. Add the new captures and a regression
   check before proposing a pin change.
4. Update the compatibility table and release notes when changing the profile.
   Update the target commit in affected manifests and document any required
   migration. Run the [project checks](../CONTRIBUTING.md) against the new profile.
