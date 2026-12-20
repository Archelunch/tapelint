# tapelint

Check structured output schemas before sending them to a model. For example, a step declared as `after, before, delta` asks a decoder that follows declaration order to produce the result before the operands. tapelint flags this order and can move `after` to the end.

## Build and check

Build from the repository root with Rust 1.93 or newer.

```sh
cargo build --locked --release --bin tapelint
export PATH="$PWD/target/release:$PATH"
tapelint check --strict crates/tapelint-cli/tests/fixtures/invoice_dto.json
tapelint check --format json crates/tapelint-cli/tests/fixtures/alphabetical_ledger.json
```

The first check should pass. The second demonstrates an ordering error and exits with status 1. Use `--format sarif` for code scanning. Warnings fail the check with `--strict`.

Static checks read JSON Schema, Pydantic, DSPy signatures, dataclasses, TypedDict, Zod, Ax signatures and TypeScript object types without running the source. Local JSON pointers can resolve nested definitions. Dynamic declarations and external references may be skipped.

- Run `tapelint init` to create `tapelint.toml`. Configure [rule severities](skills/tapelint/RULES.md) and [domain-specific field pairs](tapelint.example.toml). A check uses one configuration, discovered from the first path or supplied with `--config`.
- Use `tapelint check --fix <file>` to reorder supported JSON Schema, Pydantic, DSPy, Zod and Ax declarations in place. Review the diff. Reordering can affect consumers, and the JSON formatter can change whitespace.
- Pass `--instructions` to check prompt and schema conflicts. Use `tapelint budget --max-tokens 2048 --reserve 256` to estimate a token split. The endpoint determines whether a cap is enforced.

## Editors

Start `tapelint lsp` over standard input and output. Configure the editor's LSP client with the command `["tapelint", "lsp"]` and the file types you want checked. For example, in Neovim with a built-in LSP client that supports `vim.lsp.config` and `vim.lsp.enable`:

```lua
vim.lsp.config("tapelint", {
  cmd = { "tapelint", "lsp" },
  filetypes = { "json", "python", "typescript", "typescriptreact", "javascript", "javascriptreact" },
})
vim.lsp.enable("tapelint")
```

The server checks open buffers on full-text changes and save. It reports UTF-16 positions and clears diagnostics on close. A quick fix for an eligible ordering issue and `source.fixAll.tapelint` both propose a document-wide edit. The editor applies the changes. The server never writes the file.

## Endpoint probes

Probes send requests and may incur charges. By default the CLI reads `OPENROUTER_API_KEY` only for `https://openrouter.ai/api/v1`. Other endpoints can use `--api-key-env NAME`. A custom `--schema` is sent to the endpoint in applicable modes.

```sh
tapelint probe --base-url http://localhost:8000/v1 --model local \
  --mode key-order --reps 2 --emit-scorecard markdown
```

Use `--mode all` for key order, token starvation and concurrent load. Run `--mode prefix-proof` separately to compare three field naming variants. Exit status 2 indicates an unhealthy result or a probe error. See the [provider scorecard](docs/PROVIDER_SCORECARD.md) and [scheduled refresh instructions](docs/scorecard.md).

## MCP

Run `tapelint mcp` over stdio for `tapelint_check` and `tapelint_probe`. Use a trusted client with access only to the files it needs. The default authenticated endpoint is OpenRouter. To use another endpoint, set `TAPELINT_MCP_BASE_URL` and set `TAPELINT_MCP_API_KEY_ENV` to the name of its key variable. Other endpoints can receive built-in probes without credentials. Only the configured endpoint can receive a custom schema.

## License

[MIT](LICENSE)
