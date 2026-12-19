# tapelint (npm package)

Native Rust linter and live wire-order probe for LLM structured-output schemas (`Zod`, `@ax-llm/ax`, JSON Schema, Pydantic, DSPy).

## Install

```bash
npm install -D tapelint
# or run directly
npx tapelint check src/
```

## Programmatic usage

```ts
import { check } from "tapelint";

const { status, report } = check(["src/schemas.ts"], { strict: true });
```

## Binary resolution

The launcher resolves the native `tapelint` binary in order:

1. `TAPELINT_BIN` environment variable
2. Platform optional dependency (`@tapelint/<platform>-<arch>`)
3. Local Cargo build (`target/release/tapelint` or `target/debug/tapelint`)
4. `tapelint` on `PATH`
