# Tapelint for Node.js

The same LLM can return JSON fields in different orders on different providers. Tapelint checks dependencies in Zod and TypeScript declarations without running your code. Use [endpoint probes](https://github.com/Archelunch/tapelint#endpoint-probes) to compare the replies from your primary and backup providers.

## Build from source

Try the bundled example from the repository root. The check reports TL001 and exits with status 1.

```sh
cargo build --locked --release --bin tapelint
node bindings/npm/bin/tapelint.js check examples/average.json
```

## Programmatic usage

```ts
const { check } = require("./bindings/npm");

const { status, report } = check(["examples/average.json"], { strict: true });
```

## Binary resolution

The launcher checks these locations in order.

1. `TAPELINT_BIN` environment variable
2. Platform optional dependency (`@tapelint/<platform>-<arch>`)
3. Local Cargo build in a source checkout (`target/release/tapelint` or `target/debug/tapelint`)
4. `tapelint` on `PATH`
