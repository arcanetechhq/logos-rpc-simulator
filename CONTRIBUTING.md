# Contributing

A scenario that uses existing RPC routes can be added as JSON and block
fixtures. Follow [Add a scenario](docs/scenarios.md), run `validate` locally,
and include the expected client observations in the pull request. The CI job
validates every manifest in `scenarios/`.

For a wire mismatch, use the [Bedrock behavior mismatch form](https://github.com/arcanetechhq/logos-rpc-simulator/issues/new?template=bedrock-mismatch.yml)
and attach the captured response from the relevant Bedrock version. For a case
that needs new routes or fixtures, use the [new scenario form](https://github.com/arcanetechhq/logos-rpc-simulator/issues/new?template=scenario-request.yml).
A small, reproducible request makes it easier to turn an issue into a
regression test. When proposing a different Bedrock version, follow the
[compatibility update procedure](docs/compatibility.md#check-a-new-bedrock-version).

Run the project checks from the repository root with Rust 1.88 or later and
Node.js 20 or later:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked && node examples/reorg-demo.mjs
```
