# Tapelint

[![CI](https://github.com/Archelunch/tapelint/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Archelunch/tapelint/actions/workflows/ci.yml)
[![GitHub release](https://img.shields.io/github/v/release/Archelunch/tapelint)](https://github.com/Archelunch/tapelint/releases/latest)
[![PyPI](https://img.shields.io/pypi/v/tapelint)](https://pypi.org/project/tapelint/)
[![crates.io](https://img.shields.io/crates/v/tapelint)](https://crates.io/crates/tapelint)
[![Rust API](https://img.shields.io/crates/v/tapelint-eval?label=Rust%20API)](https://docs.rs/tapelint-eval/)
[![npm pending](https://img.shields.io/badge/npm-pending-lightgrey)](docs/build.md#nodejs-from-source)
[![MIT license](https://img.shields.io/github/license/Archelunch/tapelint)](LICENSE)

**Catch wrong values in valid JSON from LLMs.** Tapelint checks each reply against your schema and reference data. Compare two runs to see which cases got worse, which fields changed and whether a retry fixed the problem.

[Quick start](#quick-start) · [Check a reply](#check-a-reply) · [Compare runs](#compare-runs) · [Provider audit](#provider-audit) · [Audited providers](#audited-providers) · [Audited models](#audited-models) · [Agent tools](docs/agents.md)

## Quick start

Choose one way to install the CLI. The demo runs locally with no API key or model calls.

| Install | Command | What you get |
| --- | --- | --- |
| [Python 3.9+](https://pypi.org/project/tapelint/) | `python -m pip install tapelint` | Python library and CLI |
| [Rust 1.93+](https://crates.io/crates/tapelint) | `cargo install tapelint --locked` | CLI |
| [Standalone](https://github.com/Archelunch/tapelint/releases/latest) | Extract the archive for your system and put `tapelint` on your PATH | CLI for macOS, Linux or Windows |

```sh
tapelint audit --demo
```

Look for **8 valid** and **7 correct answers**. One reply subtracts the wrong inputs and copies the result into another field. The arithmetic checks out. Comparing the inputs with the reference catches the mistake.

- **Rust library** · Run `cargo add tapelint-eval` in your project. [Rust example](crates/tapelint-eval/README.md)
- **JavaScript and TypeScript** · The npm release is pending. [Build from source](docs/build.md#nodejs-from-source) with Node.js 18+ and Rust, or use `npm install tapelint` once the [package](bindings/npm/README.md) is available.
- **VS Code and Cursor** · Install the CLI first. Download the `.vsix` from [Releases](https://github.com/Archelunch/tapelint/releases/latest), then choose **Extensions → Install from VSIX**. [Editor setup](bindings/vscode/README.md)

## Check a reply

[Python](bindings/python/README.md) · [JavaScript and TypeScript](bindings/npm/README.md) · [Rust](crates/tapelint-eval/README.md)

An order contains two items. Your model returns three. The schema can tell you that `quantity` is an integer. The reference tells you whether it is the right integer.

```python
from tapelint import evaluate

result = evaluate(
    response='{"quantity":3}',
    schema={
        "type": "object",
        "properties": {"quantity": {"type": "integer"}},
        "required": ["quantity"],
    },
    expected={"quantity": 2},
)
print(result["schema"], result["full"], result["diff"])
# pass fail ['/quantity']
```

<details>
<summary>JavaScript and TypeScript</summary>

```js
import { evaluate } from "tapelint";

const result = evaluate({
  response: '{"quantity":3}',
  schema: {
    type: "object",
    properties: { quantity: { type: "integer" } },
    required: ["quantity"]
  },
  expected: { quantity: 2 }
});
console.log(result.schema, result.full, result.diff); // pass fail [ '/quantity' ]
```

</details>

<details>
<summary>Rust</summary>

```rust
use tapelint_eval::Evaluator;

fn main() {
    let record = r#"{
        "version": 1,
        "case": {
            "id": "order",
            "schema": {
                "type": "object",
                "properties": {"quantity": {"type": "integer"}},
                "required": ["quantity"]
            },
            "expected": {"quantity": 2}
        },
        "attempt": {"raw": "{\"quantity\":3}"}
    }"#;
    let result = Evaluator::default().evaluate(record).unwrap();
    assert_eq!(result.schema, "pass");
    assert_eq!(result.full, "fail");
    assert_eq!(result.diff, ["/quantity"]);
}
```

</details>

Pass the original response text before your framework parses it. Use `evaluate` for one reply, `replay` for saved attempts and `compare` for paired runs. Leave out `expected` when you lack a reference. Tapelint can still check parsing, schema validity and key order. Answer correctness stays unknown.

## Compare runs

Try a provider comparison with saved replies. From the root of a [source checkout](https://github.com/Archelunch/tapelint), run the following command offline.

```sh
tapelint compare docs/provider-audit/payouts/primeintellect.jsonl \
  docs/provider-audit/payouts/inworld.jsonl --varying provider --checks target
```

```text
4 matched · 0 missing · 0 excluded
schema  4 → 4  gains 0  losses 0  unknown 0
target  3 → 1  gains 0  losses 2  unknown 0
```

Both routes returned four valid replies. With the same Qwen4 model, the second route got two more payouts wrong. Look for `payout-2` and `payout-3` in the report. Both replies understated `/refunds_cents` and reported a credit. The correct results were a debit and a zero balance.

For your own runs, [save one attempt per JSONL line](docs/evaluation.md) and keep the same case IDs across runs. Keep captures and reports private.

| Task | Command |
| --- | --- |
| Check saved replies and retries | `tapelint replay run.jsonl` |
| Find where the request, reply or application value changed | `tapelint inspect run.jsonl --format html > report.html` |
| Fail CI on regressions | `tapelint compare before.jsonl after.jsonl --strict` |
| Check a schema before inference | `tapelint check schema.json` |

[Replay and comparison](docs/evaluation.md) covers retries and missing pairs. For experiments, see [confidence bounds](docs/statistics.md). [Lint checks](docs/lint.md) are advisory by default. A warning suggests a change to test. It leaves your declaration untouched.

## Provider audit

[Interactive report](https://pavlukhinlab.com/tapelint/provider-audit/) · [All 258 listings (CSV)](docs/provider-audit/routes.csv) · [Methods and failures](docs/provider-audit/README.md)

On **19–21 December 2026**, we tested all **253 active routes** in our OpenRouter snapshot. A route is one model and one requested endpoint tag. The snapshot covered **20 models from 12 publishers** and **65 provider names**. Five inactive listings were skipped.

- **Key order.** Of 237 strict-schema routes, 165 preserved the declared order, [24 returned alphabetical keys](docs/provider-audit/README.md#alphabetical-output), one followed the required list, 21 gave mixed results and 26 had incomplete evidence. We tested 16 more routes with prompts alone.
- **Answer quality.** Only 2 of 665 reordered replies in a simple task had wrong values. On a harder balance task, Qwen4 35B A3B on PrimeIntellect scored 16/16 with steps first and 0/16 with alphabetical fields. [Task results](docs/provider-audit/README.md#when-did-order-matter)
- **Missing answers.** Of 4,901 requests, 26 hit a length limit with no recorded text. In 20 of those, reported reasoning consumed the entire completion budget. [Delivery and token limits](docs/provider-audit/README.md#delivery-and-token-limits)

These observations describe the tested requests. Field order alone cannot tell you which layer changed the sequence or how accurate the answer will be on your data.

### Audited providers

We sent requests to all **65 providers** listed below. These are OpenRouter service names. One organization can operate several services.

| A–Z | Providers |
| --- | --- |
| A–C | AkashML, Alibaba, Amazon Bedrock, Anthropic, Anyscale, Azure, Baidu, BaseTen, Chutes, Claude Platform on AWS, Cloudflare, Cohere, CoreWeave, Crusoe |
| D–F | Darkbloom, DeepInfra, DeepSeek, DekaLLM, DigitalOcean, Doubleword, Featherless, Fireworks, Friendli |
| G–L | Google, Google AI Studio, Hyperbolic, Inceptron, Inferact vLLM, InferenceNet, Inworld, Io Net, Ionstream, KT |
| M–O | Makora, Mistral, Modal, ModelRun, Moonshot AI, Morph, Near AI, Nebius, Nex AGI, NextBit, OpenAI, OpenInference |
| P–R | Parasail, Pareto Inference, Particle AI, Pearl Research, Perplexity, PrimaLabs, PrimeIntellect, Reka, Relace, River |
| S–Z | Sail Research, SambaNova, SiliconFlow, StepFun, StreamLake, Tenstorrent, Together, Venice, Wafer, Z.AI |

**63 providers** returned at least one reply matching the requested model and provider. DeepSeek and OpenInference returned no matching reply on their own routes. SambaNova matched, but its 11 prompt-only replies failed JSON parsing. That left **62 providers** with at least one usable reply.

### Audited models

| Publisher | Models |
| --- | --- |
| Amazon | Ergo 1.0 |
| Anthropic | Claude Haiku 5.5, Claude Sonnet 5.5 |
| DeepSeek | DeepSeek V4.1 Flash (1214) |
| Google | Gemini Helium, Gemma 4 31B IT |
| Meta | Muse Glimmer 1.5 |
| Mistral AI | Mistral 5 Flash, Mistral 5 Nano |
| Moonshot AI | Kimi K3.1 Pro |
| NVIDIA | Nemotron 3 Super 120B A12B, Nemotron 3 Ultra 550B A55B |
| OpenAI | GPT-5.6 Luna, GPT-5.6 Terra, GPT-6.2 Sol |
| Prime Intellect | Intellect 4 |
| Qwen | Qwen3.8 Flash, Qwen4 35B A3B, Qwen4 Max |
| Z.ai | GLM 5.3 Flash |

[Route counts for each model and provider](docs/provider-audit/coverage.md)

## Run your own evaluation

| Start with | Guide |
| --- | --- |
| A DSPy, PydanticAI or Ax application | [Capture raw replies, retries and the value your app used](docs/first-run.md) |
| Your own prompts, schemas and labeled examples | [Run a prediction function, generate schema variants and score paired cases](docs/experiments.md) |
| A local inference server | [Check model availability and structured output support](docs/providers.md#start-with-a-local-server) |
| OpenAI, Anthropic, Gemini, OpenRouter or an OpenAI-compatible API | [Compare providers, control spending and resume a run](docs/providers.md#compare-providers-on-the-same-dataset) |
| An editor or coding agent | [Language server](docs/lint.md) · [MCP setup](docs/agents.md) · [Debugging skill](skills/tapelint/SKILL.md) · [Audit skill](skills/tapelint-audit/SKILL.md) |
| A research question | [Audit protocol](docs/audit.md) · [Built-in suites](examples/suites/) · [Benchmark design](docs/benchmark.md) · [Prime Intellect Verifiers](docs/verifiers.md) |
| A recurring check | [Configure a weekly watchlist](docs/scorecard.md) · [Explore the example observatory](docs/observatory/README.md) |

Replay, lint and previews run offline. Live provider requests and your own prediction functions can incur charges. The weekly monitor checks only the routes you configure.

[Build from source](docs/build.md) · [Changelog](CHANGELOG.md) · [Report an issue](https://github.com/Archelunch/tapelint/issues) · [MIT license](LICENSE)
