# Tapelint

Test structured LLM replies against your own data. Compare providers, models and schemas, then see which cases regressed and which fields changed.

## Three valid replies. Who owes whom?

A merchant received $7.29 in settled payments and issued $13.21 in refunds. The merchant **owes $5.92**. We sent the same fictional transactions and output schema to Qwen4 35B A3B through three OpenRouter endpoints.

| Requested endpoint | Payments | Refunds | Reported net | Schema |
| --- | ---: | ---: | --- | --- |
| PrimeIntellect | $7.29 | $13.21 | $5.92 debit | Pass |
| Inworld | $7.29 | $4.51 | $2.78 credit | Pass |
| Modal | $7.29 | $4.04 | $3.25 credit | Pass |

All three subtractions work. Two replies understated the refunds and reversed the direction of payment. Tapelint checks the source values, the calculation and the output format separately.

## Quick start

Choose one installation method. The demo uses saved examples and runs offline without an API key.

| Environment | Install | Try it |
| --- | --- | --- |
| [Python](https://pypi.org/project/tapelint/) 3.9+ | `python -m pip install tapelint` | `tapelint audit --demo` |
| [Node.js / TypeScript](https://www.npmjs.com/package/tapelint) 18+ | `npm install tapelint` | `npx tapelint audit --demo` |
| [Rust CLI](https://crates.io/crates/tapelint) 1.93+ | `cargo install tapelint --locked` | `tapelint audit --demo` |

For a Rust application, run `cargo add tapelint-eval` in your project. Python and Node packages include the library and the CLI. Keep npm's optional dependencies enabled so it can install the native binary for your platform.

You can also [download a standalone CLI or the VS Code extension](https://github.com/Archelunch/tapelint/releases/latest). The extension requires the CLI.

### Replay the four payouts

Run this from the root of a [source checkout](https://github.com/Archelunch/tapelint). With a project-local npm install, use `npx tapelint` in place of `tapelint`.

```sh
tapelint compare docs/provider-audit/payouts/primeintellect.jsonl \
  docs/provider-audit/payouts/inworld.jsonl --varying provider --checks target
```

All eight replies pass the schema. Correct net amounts fall from **3/4 to 1/4**. Payouts 2 and 3 regress. Payout 4 is wrong on both routes. Substitute `modal.jsonl` for `inworld.jsonl` to see the same two losses.

## What we found on OpenRouter

[Read the interactive investigation](https://pavlukhinlab.com/tapelint/provider-audit/) · [Findings and methods](docs/provider-audit/README.md) · [Filter all 258 listings](docs/provider-audit/routes.csv)

Look up a route, inspect field order and compare answers case by case. For offline use, open [`docs/provider-audit/index.html`](docs/provider-audit/index.html) from a checkout.

Our December 2026 snapshot covered **20 models and 65 provider names**. A route pairs a model with a requested endpoint tag. We tried all 253 active routes, sending strict schemas to 237 and prompt-only checks to 16. At least one reply matched the requested model and provider on 245 routes across 63 providers.

| Eight field-order checks | Strict routes |
| --- | ---: |
| Followed the declared properties | 165 |
| Returned keys alphabetically | 24 |
| Followed the `required` list (Kimi K3.1 Pro on Fireworks) | 1 |
| Mixed results | 21 |
| Incomplete evidence | 26 |

The [24 alphabetical routes](docs/provider-audit/README.md#alphabetical-output) spanned Modal, Inworld, Wafer, DigitalOcean, Baidu, Google Vertex, Moonshot AI, SiliconFlow, StreamLake and Venice. Results varied by task. In a later test, two Wafer routes kept the requested order on 16 GLM balance cases.

- **Field order sometimes mattered.** On 16 account statements, Qwen4 on PrimeIntellect got 16 balances right with steps first and none with alphabetical fields. In a simpler test across routes, only 2 of 665 out-of-order replies contained a wrong value.
- **Correct arithmetic hid wrong inputs.** In a counter task, 58 of 428 replies that passed both subtraction and copying checks still gave the wrong answer.
- **Parsing hid an order change.** A DSPy prediction showed the declared field order even though the raw reply began with the result. In a separate tool test, ten routes consistently reported parameters in alphabetical order.
- **Some calls produced no answer.** Of 4,901 audit requests, 26 hit the length limit without recorded text. In 20 of those, reported reasoning used the entire completion budget. The [failure breakdown](docs/provider-audit/README.md#delivery-and-token-limits) also covers rate limits, parsing and schema errors.

These synthetic tasks reveal what came back. They cannot identify which layer changed the order. Use [the audit protocol](docs/audit.md) on your own routes before changing a schema or choosing a provider.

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

[Rust](crates/tapelint-eval/README.md), [Python](bindings/python/README.md) and [JavaScript or TypeScript](bindings/npm/README.md) run the same Rust evaluator in process. With the Python package installed, replay the payout example from the repository root.

```python
from pathlib import Path
import tapelint as tl

payouts = Path("docs/provider-audit/payouts")
before = tl.load(payouts / "primeintellect.jsonl")
after = tl.load(payouts / "inworld.jsonl")
change = tl.compare(before, after, varying="provider", checks=["target"])
print(change["target"]["loss"])  # 2
```

Use `evaluate` for one reply, `replay` for a saved run and `compare` for paired changes. Without reference values you can still check delivery, parsing and schema validity. A missing correctness verdict stays unknown.

## Test a change before shipping it

1. **Check the grader.** Try `tapelint eval --suite stock --validate-grader`. The [five built-in suites](examples/suites/) include correct answers and schema-valid mistakes. To see how equal scores hide different failures, run `tapelint inspect examples/suites/invoices.jsonl --suite invoices`.
2. **Hold the inputs fixed.** Change one setting at a time. The [provider audit](docs/audit.md) checks key order, dependent values and signs of reasoning budget exhaustion. A different output order alone cannot identify which layer changed it.
3. **Review individual losses.** Use `tapelint compare before.jsonl after.jsonl --strict` in CI for saved attempts. Add `--format json` for automation or `--format html` for a local report. [Comparison rules](docs/statistics.md) explain missing evidence and confidence bounds.

Offline checks and replay make no model calls. Live probes, approved provider runs and your prediction functions can incur charges. Keep requests, replies and reports private.

## Integrations and monitoring

- **Inference** supports OpenAI, Anthropic, Gemini, OpenRouter and OpenAI-compatible endpoints, including local Chat Completions servers. Use a callback for other transports.
- **Editors** can run `tapelint lsp` or use the [VS Code and Cursor extension](bindings/vscode/README.md) for diagnostics and code actions.
- **Benchmarks** can follow the [evaluation guide](docs/benchmark.md) or use the optional [Prime Intellect Verifiers integration](docs/verifiers.md).
- **Monitoring** runs eight checks on each configured route and effort level. The [weekly scorecard](docs/scorecard.md) is opt-in. Open the [observatory](docs/observatory/index.html) locally to explore [synthetic examples](docs/observatory/README.md) until a measured history is available.

[Build and installation guide](docs/build.md) · [Changelog](CHANGELOG.md) · [MIT license](LICENSE)
