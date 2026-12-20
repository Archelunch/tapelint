# tapelint (npm package)

Native Rust linter and live wire-order probe for LLM structured-output schemas (`Zod`, `@ax-llm/ax`, JSON Schema, Pydantic, DSPy).

## Build from source

From the repository root, run the following commands.

```sh
cargo build --locked --release --bin tapelint
node bindings/npm/bin/tapelint.js --help
```

## Programmatic usage

```ts
const { check } = require("./bindings/npm");

const { status, report } = check(["src/schemas.ts"], { strict: true });
```

## Binary resolution

The launcher checks these locations in order.

1. `TAPELINT_BIN` environment variable
2. Platform optional dependency (`@tapelint/<platform>-<arch>`)
3. Local Cargo build in a source checkout (`target/release/tapelint` or `target/debug/tapelint`)
4. `tapelint` on `PATH`
