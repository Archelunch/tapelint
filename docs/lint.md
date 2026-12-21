# Check a schema before running a model

If a declaration puts `total` before `tax`, the model may have to write the total before producing the values it needs. The client or server may also change the order. A lint warning gives you a hypothesis to test with [paired examples](experiments.md).

## Try a warning

From the repository root with the [CLI installed](build.md), run the following commands.

```sh
workdir=$(mktemp -d)
cp examples/average.json "$workdir/average.json"
tapelint check "$workdir/average.json"
```

The example triggers TL001. Built-in rules are advisory by default. Use `--strict` to fail on warnings or `--format sarif` for code scanning. Run `tapelint init` to create `tapelint.toml`. Set [rule severities](../skills/tapelint/RULES.md) and [domain-specific field pairs](../tapelint.example.toml) there. The first path determines which configuration applies unless you supply `--config`.

The next command edits the copy in place. Review the diff. Formatting and the order of the required list can also change. To isolate a property-order change, use experiment variants instead.

```sh
tapelint check --fix "$workdir/average.json"
```

## Supported declarations

`tapelint check path/to/schemas` reads JSON Schema, Pydantic, DSPy signatures, dataclasses, TypedDict, Zod, Ax signatures and TypeScript object types without executing source code. Local JSON pointers can resolve nested definitions. Dynamic declarations and external references may be skipped. Automatic reordering supports eligible JSON Schema, Pydantic, DSPy, Zod and Ax declarations.

Use `--instructions` to check for prompt conflicts. For token limits, `tapelint budget --target vllm --max-tokens 8192 --reserve 256` suggests a reasoning limit of 7,936. Verify that the endpoint honors the setting.

## Editor integration

Use the [VS Code or Cursor extension](../bindings/vscode/README.md) or start `tapelint lsp` over standard input and output. In Neovim with `vim.lsp.config` and `vim.lsp.enable`, add the following configuration.

```lua
vim.lsp.config("tapelint", {
  cmd = { "tapelint", "lsp" },
  filetypes = { "json", "python", "typescript", "typescriptreact", "javascript", "javascriptreact" },
})
vim.lsp.enable("tapelint")
```

Quick Fix targets one eligible declaration. Use `source.fixAll.tapelint` for the document. The editor applies the edits.
