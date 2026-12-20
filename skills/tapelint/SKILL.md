---
name: tapelint
description: Audit LLM structured-output schemas and live endpoints for causal key-order traps, silent router sorting, and token starvation. Use when authoring or reviewing Pydantic, DSPy, Zod, @ax-llm/ax, or JSON Schema outputs, investigating corrupted audit fields or truncated reasoning replies, or sizing reserve-tail token budgets.
---

Check that inputs precede their results in both the declared schema and the returned JSON.

## Workflow

1. **Lint static schemas first.**
   Run `tapelint check <paths...>` (or invoke the `tapelint_check` MCP tool) against every modified `.py`, `.ts`, `.tsx`, `.js`, or `.json` schema file.
   Done when every targeted file is scanned and all reported `TL001`-`TL010` diagnostics are listed with `file:line:col`.

2. **Fix schema hazards in source order.**
   When `tapelint check` reports findings, read [`RULES.md`](RULES.md) for rule semantics, causal ordering fixes, and false-positive boundaries.
   - For JSON Schema files with `TL001`/`TL002`, run `tapelint check --fix <file>` or reorder `properties` and `required` directly so inputs and step derivations precede computed results.
   - For Pydantic, DSPy, Zod and `@ax-llm/ax`, use `tapelint check --fix <file>` on simple static declarations. Review the diff and manually address skipped dynamic declarations.
   - Re-run `tapelint check <paths...>` until every Error (`TL001`, `TL002`, `TL005`, `TL007`, `TL008`, `TL009`) clears.
   Done when `tapelint check` exits `0` on all touched schema files.

3. **Probe live endpoints when diagnosing runtime or router behavior.**
   Run when validating a new model/router route, seeing alphabetical keys on the wire despite causal source schemas, or debugging `finish_reason="length"` / empty JSON replies.
   - Pass credentials exclusively by env-var name via `--api-key-env <ENV_VAR>` so keys stay out of commands and logs.
   - Check wire key order and placeholder fabrication: `tapelint probe --base-url <url> --model <id> --mode key-order [--schema <schema.json>] --reps 8`.
   - Compare matched ledger schemas with `--mode prefix-proof` on a pinned route. Budget three calls per repetition. Use `--emit-scorecard markdown` for a summary.
   - Check reasoning-budget starvation: `tapelint probe --base-url <url> --model <id> --mode starvation --max-tokens 2048 --reserve 256`.
   - Check concurrent guided-decoding health: `tapelint probe --base-url <url> --model <id> --mode load`.
   Read the **Live Probe Failure Kinds** section of [`RULES.md`](RULES.md) to interpret non-zero (`exit 2`) reports and sub-provider breakdowns.
   Done when every target endpoint/provider returns `healthy: true` or failing sub-providers are documented for routing exclusion.

4. **Size reserve-tail budgets for reasoning models.**
   When a reasoning model shares `max_tokens` between thinking tokens and structured JSON output, run `tapelint budget --max-tokens <N> --reserve <R> --target <vllm|openrouter|litellm|dspy|ax>` to emit the exact provider config leaving `<R>` tokens for the final JSON tail.
   Done when the caller configures an explicit reasoning cap (`max_tokens - reserve`) and handles `finish_reason == "length"` explicitly rather than silently parsing truncated output.

## Disclosed reference

- [`RULES.md`](RULES.md): Rule catalog (`TL001`-`TL010`), causal field ordering recipes, business-DTO boundaries, and live probe failure kinds. Read when interpreting any diagnostic or probe failure.
