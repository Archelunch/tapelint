# tapelint

An LLM can pass your tests on one OpenRouter provider and give different answers on another. If your application uses a fallback, check both providers with examples you can verify.

Tapelint checks your schema for fields that depend on values the model writes later. Its [endpoint probes](#endpoint-probes) check the order of fields in the reply and whether the model runs out of room to answer. Your application still needs to verify the values.

## A field order problem you can catch locally

For example, alphabetical order puts `result` before `rhs`, the second number in an equation. If the model fills in the fields from left to right, here's what it has to write.

```text
                lhs     op    result    rhs
As declared     128548   /       ?       3

                lhs     op      rhs     result
After the edit  128548   /       3        ?
```

A schema check can catch that dependency before a request goes out. Use a [probe](#endpoint-probes) to check the order that comes back. If your application imports the calculation, recompute it against the source numbers.

## Try it on a copy

From the repository root, build with Rust 1.93 or newer. The [example](examples/average.json) has one deliberate ordering error.

```sh
cargo build --locked --release --bin tapelint
export PATH="$PWD/target/release:$PATH"
workdir=$(mktemp -d)
cp examples/average.json "$workdir/average.json"
tapelint check "$workdir/average.json"
```

Expect TL001 on line 12 and exit status 1. The next command edits the copy in place. Check the file again to see whether the error is gone.

```sh
tapelint check --fix "$workdir/average.json"
tapelint check "$workdir/average.json"
```

## Check your project

Run `tapelint check path/to/schemas`. Use `--strict` to fail on warnings or `--format sarif` for code scanning. For a clean example, try `tapelint check --strict crates/tapelint-cli/tests/fixtures/invoice_dto.json`.

Static checks read JSON Schema, Pydantic, DSPy signatures, dataclasses, TypedDict, Zod, Ax signatures and TypeScript object types without running the source. Local JSON pointers can resolve nested definitions. Dynamic declarations and external references may be skipped.

- Run `tapelint init` to create `tapelint.toml`. Configure [rule severities](skills/tapelint/RULES.md) and [domain-specific field pairs](tapelint.example.toml). A check uses one configuration, discovered from the first path or supplied with `--config`.
- Use `tapelint check --fix <file>` to reorder supported JSON Schema, Pydantic, DSPy, Zod and Ax declarations in place. Review the diff. Reordering can affect consumers, and the JSON formatter can change whitespace.
- Pass `--instructions` to check prompt and schema conflicts. If a model runs out of room for JSON, try `tapelint budget --target vllm --max-tokens 8192 --reserve 256`. This suggests a reasoning limit of 7,936. Check a real reply to see whether the endpoint honors it.

## Editors

For VS Code or Cursor, install the [Tapelint extension](bindings/vscode/README.md) from a VSIX file. Set `tapelint.path` to the absolute path of the executable if it is missing from the editor's PATH.

For other clients, start `tapelint lsp` over standard input and output. Configure the editor's LSP client with the command `["tapelint", "lsp"]` and the file types you want checked. For example, in Neovim with a built-in LSP client that supports `vim.lsp.config` and `vim.lsp.enable`, add this to your configuration.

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

## Building packages

See the [build and test guide](docs/build.md) for Cargo, Python, npm, Homebrew and VSIX packages.

## License

[MIT](LICENSE)
