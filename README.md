# Logos RPC Simulator

**Reproduce Bedrock reorgs and RPC failures in your client's CI.**

Point your indexer, wallet, explorer, or bridge at a local Bedrock HTTP
endpoint. Your test controls the chain history and faults through versioned
JSON scenarios.

**Bedrock 0.4.2 · Scenario schema 1**

[Download v0.1.0](https://github.com/arcanetechhq/logos-rpc-simulator/releases/tag/v0.1.0) ·
[Compatibility](docs/compatibility.md) ·
[CI](https://github.com/arcanetechhq/logos-rpc-simulator/actions/workflows/ci.yml) ·
[Add a scenario](docs/scenarios.md)

## Quickstart

Choose the Linux x86-64 or macOS arm64 archive from the
[release](https://github.com/arcanetechhq/logos-rpc-simulator/releases/tag/v0.1.0),
and download `SHA256SUMS` to the same directory. Set `archive` to the file
you downloaded. For example, on Linux x86-64:

```sh
archive=logos-rpc-simulator-v0.1.0-linux-x86_64.tar.gz
awk -v asset="$archive" '$2 == asset' SHA256SUMS | shasum -a 256 -c - &&
  tar -xzf "$archive" &&
  cd "${archive%.tar.gz}" &&
  ./logos-rpc-simulator serve scenarios/reorg-v1.json
```

Use the printed `base_url` (by default `http://127.0.0.1:8787`) as your client's
Bedrock URL. The [usage guide](docs/usage.md) covers advancing a scenario by
hand, running in CI, and the HTTP endpoints.

## Run the reorg demo

From the extracted release, with Node.js 20+:

```sh
node examples/reorg-demo.mjs ./logos-rpc-simulator
```

The demo starts a simulator and a separate reference indexer. It checks that
the old record rolls back while its block remains readable by ID, then checks
that the competing record finalizes once.

![Terminal recording showing rollback, the retained old block, and finalization](docs/assets/reorg-demo.gif)

[Raw terminal recording](docs/assets/reorg-demo.cast) ·
[Reference indexer](examples/reorg-indexer.mjs) ·
[CI workflow](.github/workflows/ci.yml)

CI uploads `reorg-report.json` with the simulator and Bedrock versions,
scenario hash, observed index snapshots, and RPC diagnostics. Set
`LOGOS_REORG_REPORT` to save the same report locally. The [usage guide](docs/usage.md)
also shows how to run the demo from a source checkout.

## Contributing

See [Add a scenario](docs/scenarios.md) for a minimal manifest, or
[Contributing](CONTRIBUTING.md) for validation commands and issue forms.
