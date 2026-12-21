# Tapelint

Evaluate structured LLM outputs on your own data. Compare models, providers and schemas, then see which cases improved, which regressed and which fields changed.

An invoice lists a subtotal of 1,200 cents and tax of 85 cents. A model returns this valid JSON.

```json
{"subtotal": 1200, "tax": 80, "total": 1280, "currency": "USD"}
```

The numbers add up. The model copied the tax incorrectly, so the total is five cents short. Tapelint checks the schema, the calculation and the source values separately.

## Quick start

From a source checkout with Rust 1.93 or later, run this offline example. It uses saved replies and needs no API key.

```sh
cargo install --locked --path crates/tapelint-cli
tapelint inspect examples/suites/invoices.jsonl --suite invoices
```

The example compares three ways to order the same four fields.

| Field order | Accepted by schema | Correct against source | Change from original |
| --- | ---: | ---: | --- |
| Original | 4/4 | 3/4 | Wrong tax and total on invoice 1 |
| Total first | 4/4 | 4/4 | Fixes invoice 1 |
| Alphabetical | 4/4 | 3/4 | Fixes invoice 1, breaks `/total` on invoice 3 |

The first and last rows have identical scores but fail on different invoices. These four synthetic cases illustrate how to read a regression report. They give too little evidence to recommend a field order.

Already have the CLI? Run `tapelint audit --demo` anywhere for a self-contained example.

## Choose a workflow

| What you have | Where to start |
| --- | --- |
| Saved model replies | [Replay attempts and compare runs](docs/evaluation.md). See the first failure, the final retry and the value the application used. |
| A DSPy, PydanticAI or Ax application | [Capture requests and replies](docs/first-run.md) with opt-in hooks for supported non-streaming clients. |
| A dataset and a prediction function | [Run an experiment](docs/experiments.md) with your prompts, schemas, references and scoring rules. Generate schema variants without editing your application. |
| A local server or hosted model | [Compare providers and settings](docs/providers.md). Preview requests, set spending limits, control concurrency and resume interrupted runs. |
| A schema or signature | [Lint the declaration](docs/lint.md) for potential dependencies, conflicting instructions and limits. Checks are advisory by default. |
| A coding agent | [Connect the MCP server](docs/agents.md) and use the [diagnosis](skills/tapelint/SKILL.md) or [evaluation](skills/tapelint-audit/SKILL.md) skill. |

## Use the library

[Rust](crates/tapelint-eval/README.md), [Python](bindings/python/README.md) and [JavaScript or TypeScript](bindings/npm/README.md) share the Rust evaluator. All three can score replies in process. For example, install the Python package and compare two attempts.

```python
import tapelint as tl

case = tl.Case(
    id="invoice-1",
    schema={"type": "object", "required": ["subtotal", "tax", "total"]},
    expected={"subtotal": 1200, "tax": 85, "total": 1285},
)
before = [case.attempt('{"subtotal":1200,"tax":85,"total":1285}')]
after = [case.attempt('{"subtotal":1200,"tax":80,"total":1280}')]

print(tl.replay(after)["reports"][0]["diff"])  # ['/tax', '/total']
print(tl.compare(before, after)["full"]["loss"])  # 1
```

Use `evaluate` for one reply, `replay` for a saved run and `compare` for paired changes. Without reference values you can still check delivery, parsing and schema validity. A missing correctness verdict stays unknown.

## Test a change before shipping it

1. **Check the grader.** Try `tapelint eval --suite stock --validate-grader`. The [five built-in suites](examples/suites/) include correct answers and schema-valid mistakes. Replace them with cases from your workload.
2. **Hold the inputs fixed.** Change one setting at a time. The [provider audit](docs/audit.md) checks key order, dependent values and signs of reasoning budget exhaustion. A different output order alone cannot identify which layer changed it.
3. **Review individual losses.** Use `tapelint compare before.jsonl after.jsonl --strict` in CI for saved attempts. Add `--format json` for automation or `--format html` for a local report. [Comparison rules](docs/statistics.md) explain missing evidence and confidence bounds.

Offline checks and replay make no model calls. Live probes, approved provider runs and your prediction functions can incur charges. Keep requests, replies and reports private.

## Integrations and monitoring

- **Inference** supports OpenAI, Anthropic, Gemini, OpenRouter and OpenAI-compatible endpoints, including local Chat Completions servers. Use a callback for other transports.
- **Editors** can run `tapelint lsp` or use the [VS Code and Cursor extension](bindings/vscode/README.md) for diagnostics and code actions.
- **Benchmarks** can follow the [evaluation guide](docs/benchmark.md) or use the optional [Prime Intellect Verifiers integration](docs/verifiers.md).
- **Monitoring** includes an opt-in [weekly scorecard](docs/scorecard.md). Open the [observatory](docs/observatory/index.html) locally to explore [reproducible examples](docs/observatory/README.md). The page labels synthetic data and replaces it when measured history is available.

[Build and installation guide](docs/build.md) · [Changelog](CHANGELOG.md) · [MIT license](LICENSE)
