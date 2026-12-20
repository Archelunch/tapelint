# Changelog

## 0.2.0

- Check JSON Schema, Python and TypeScript or JavaScript declarations for ordering, constraint and instruction issues.
- Reorder supported JSON Schema, Pydantic, DSPy, Zod and Ax fields with `check --fix`.
- Publish diagnostics and offer document edits over LSP.
- Compare response key order, prefix variants, token usage and concurrent output. Generate per-provider scorecards in Markdown or JSON.
- Calculate token budgets and expose schema checks and probes over MCP.
- Run the language server from VS Code or Cursor using the Tapelint extension.
- Refresh the provider scorecard weekly with opt-in route and spending configuration.
- Support the Cargo installation alias, Homebrew source builds and Linux wheels for glibc and musl.
