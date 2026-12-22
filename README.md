# Tapelint

[![CI](https://github.com/Archelunch/tapelint/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Archelunch/tapelint/actions/workflows/ci.yml)
[![GitHub release](https://img.shields.io/github/v/release/Archelunch/tapelint)](https://github.com/Archelunch/tapelint/releases/latest)
[![PyPI](https://img.shields.io/pypi/v/tapelint)](https://pypi.org/project/tapelint/)
[![crates.io](https://img.shields.io/crates/v/tapelint)](https://crates.io/crates/tapelint)
[![Rust API](https://img.shields.io/crates/v/tapelint-eval?label=Rust%20API)](https://docs.rs/tapelint-eval/)
[![npm pending](https://img.shields.io/badge/npm-pending-lightgrey)](docs/build.md#nodejs-from-source)
[![MIT license](https://img.shields.io/github/license/Archelunch/tapelint)](LICENSE)

**Tapelint tests structured LLM replies against your data.** Replay saved answers, compare providers and find the fields that regressed when you changed a model, prompt or schema.

[Install](#quick-start) · [Check a reply](#check-a-reply) · [Compare runs](#compare-runs) · [Audit findings](#provider-audit) · [Endpoint results](#same-model-different-endpoints) · [65 providers](#audited-providers) · [20 models](#audited-models) · [Agent tools](docs/agents.md)

## The balance was 246. The model reported 146.

We asked Qwen4 35B A3B for four running balances in `steps`, then the closing balance in `final_answer`. On [one fictional account through Inworld](https://pavlukhinlab.com/tapelint/provider-audit/#balances), the reply opened with `"final_answer": 146`. The four balances that followed were **247 → 227 → 273 → 246**. Every step was right. An app reading the closing balance would show 100 too little.

In a separate run we sent eight accounts and eight warehouse tickets through three OpenRouter endpoints with fallback disabled. We requested `steps` first. All 24 account replies passed the schema.

| Qwen4 endpoint | First field on accounts | Correct balances | Correct quantities to ship |
| --- | --- | ---: | ---: |
| PrimeIntellect `primeintellect/fp8` | `steps` | **8/8** | 7/8 |
| Modal `modal/fp8` | `final_answer` | **1/8** | 4/8 |
| Inworld `inworld` | `final_answer` | **0/8** | 1/8 |

One [Inworld warehouse reply](https://pavlukhinlab.com/tapelint/provider-audit/#warehouse) instructed the warehouse to ship **three more items** even though its line items showed zero plates and zero bowls outstanding. Check the field that triggers the shipment against the source order. [Compare all 31 endpoints on the same tasks](#same-model-different-endpoints).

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

## Provider audit

[Interactive report and raw examples](https://pavlukhinlab.com/tapelint/provider-audit/) · [258 listings and endpoint tags](docs/provider-audit/routes.csv) · [Methods](docs/provider-audit/README.md)

We tested **253 active OpenRouter routes on 19–21 December 2026**. A route pairs a model with a requested endpoint tag. We disabled fallback. For the strict checks, we varied `properties` and `required` independently, then renamed fields to change which key would come first alphabetically.

### Which endpoints returned alphabetical keys?

**24 of 237 strict-schema routes returned alphabetical keys on all eight checks.** That included every strict route we tested on Modal (6/6), Inworld (5/5) and DigitalOcean (3/3). We also saw this on specific tags from Baidu, Google Vertex, Moonshot AI, SiliconFlow, StreamLake, Venice and Wafer. Across the 24 routes, all 470 usable audit replies to nonalphabetical layouts came back in alphabetical order.

Another 165 routes followed the declared properties. Kimi K3.1 Pro on Fireworks followed the `required` list. We saw mixed patterns on 21 routes and incomplete results on 26. We tested another 16 routes with prompts alone.

### What a schema check misses

| Problem | What we observed | What to check in your application |
| --- | --- | --- |
| Two layouts produced the same field order | We asked Qwen4 for the combined result first or third. PrimeIntellect switched on all 12 pairs. Inworld and Modal returned it first in both layouts on all 12. | Compare the outgoing schema with the raw reply before scoring a schema variant. |
| The framework hid the difference | On ten selected routes, all 60 strict replies started with `combined`. DSPy showed `left` first in all 60 predictions. With the same messages and no response schema, all 60 raw replies started with `left`. | Capture the response text before parsing and retain the value the application consumed. |
| Correct arithmetic concealed bad inputs | **58 of 428** counter replies that passed subtraction and copying still had a wrong answer. GLM 5.3 Flash on `makora/fp4` reported 25 − 10 = 15 and copied 15. The source gives 36 − 51 = −15. | Check the operands against the input as well as the calculation and the final field. |
| A tool definition changed the answer | We asked Muse Glimmer which parameter came first. With the definition in the message, DeepInfra and Inworld both answered `tulip`. With the same definition in `tools`, DeepInfra answered `tulip` and Inworld answered `cabin`. No tool ran. | [Test tool definitions](https://pavlukhinlab.com/tapelint/provider-audit/#input-tests) separately from response schemas. |
| A perfect score hid missing answers | Gemini Helium got **110/110** usable replies right. We sent **120** requests. Ten hit the length limit with no recorded text, and all ten reported the entire completion budget as reasoning. | Count every request. Record finish reason, visible output and token usage separately. |

**Does order matter?** On 16 other accounts we held Qwen4, PrimeIntellect, field names and prompts fixed. With steps first, **16/16** closing balances were right. When we alphabetized the schema ourselves, **0/16** were right. Both the top level and the fields inside each step changed together. [Inspect the paired accounts](https://pavlukhinlab.com/tapelint/provider-audit/#order-only).

A changed order alone is a poor accuracy test. In the simpler first round, **663 of 665** reordered replies had every value right. We can observe what we sent and received. We cannot locate a transformation inside the router, provider or inference engine from those replies.

### Same model, different endpoints

We ran **76 cases per route** on all 24 alphabetical routes and seven comparison routes selected after the first audit. **Modal FP8 with Qwen4 passed all 22 initial value checks, then got only 1 of 8 plain balances right.** Inworld scored 46/76 on Qwen4 and 76/76 on Muse Glimmer. Test each fallback with the model and task you plan to use.

**Balances** uses `steps` and `final_answer`. **Prefixed** uses `a_steps` and `b_final_answer` and prefixes the nested fields too. **Ship** checks how many replacements a customer is still owed. Scores count correct results out of planned cases, including missing replies in the denominator. The three task columns are subsets of **All 76**. **A–Z** and **kept** describe the eight initial order checks. Across 2,356 follow-up cases, 14 hit the token limit and two remained rate limited.

| Model | Endpoint tag and initial order | Balances | Prefixed | Ship | All 76 | Missing |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| Qwen4 35B A3B | `primeintellect/fp8` · kept | 8/8 | 8/8 | 7/8 | 64/76 | 0 |
| Qwen4 35B A3B | `inworld` · **A–Z** | 0/8 | 8/8 | 1/8 | 46/76 | 0 |
| Qwen4 35B A3B | `modal/fp8` · **A–Z** | 1/8 | 8/8 | 4/8 | 51/76 | 0 |
| GLM 5.3 Flash | `z-ai/fp8` · kept | 8/8 | 8/8 | 8/8 | 73/76 | 0 |
| GLM 5.3 Flash | `baidu/fp8` · **A–Z** | 8/8 | 8/8 | 8/8 | 75/76 | 1 length stop |
| GLM 5.3 Flash | `digitalocean` · **A–Z** | 8/8 | 7/8 | 6/8 | 69/76 | 2 HTTP 429 |
| GLM 5.3 Flash | `inworld` · **A–Z** | 1/8 | 8/8 | 3/8 | 47/76 | 0 |
| GLM 5.3 Flash | `modal/fp4` · **A–Z** | 8/8 | 8/8 | 8/8 | 74/76 | 0 |
| GLM 5.3 Flash | `wafer/nvfp4` · **A–Z** | 8/8 | 8/8 | 8/8 | 76/76 | 0 |
| GLM 5.3 Flash | `wafer/us` · **A–Z** | 8/8 | 8/8 | 7/8 | 75/76 | 1 length stop |
| Kimi K3.1 Pro | `deepinfra/bf16` · kept | 8/8 | 8/8 | 8/8 | 71/76 | 0 |
| Kimi K3.1 Pro | `digitalocean` · **A–Z** | 8/8 | 8/8 | 8/8 | 76/76 | 0 |
| Kimi K3.1 Pro | `modal/mxfp4` · **A–Z** | 3/8 | 8/8 | 5/8 | 63/76 | 0 |
| Kimi K3.1 Pro | `moonshotai/highspeed` · **A–Z** | 4/8 | 8/8 | 5/8 | 64/76 | 0 |
| DeepSeek V4.1 Flash | `deepinfra/fp8` · kept | 8/8 | 8/8 | 8/8 | 71/76 | 0 |
| DeepSeek V4.1 Flash | `digitalocean` · **A–Z** | 4/8 | 8/8 | 4/8 | 60/76 | 0 |
| DeepSeek V4.1 Flash | `inworld` · **A–Z** | 7/8 | 8/8 | 6/8 | 65/76 | 0 |
| DeepSeek V4.1 Flash | `modal` · **A–Z** | 5/8 | 8/8 | 6/8 | 61/76 | 0 |
| DeepSeek V4.1 Flash | `modal/fast` · **A–Z** | 3/8 | 8/8 | 4/8 | 58/76 | 0 |
| DeepSeek V4.1 Flash | `streamlake/fp8` · **A–Z** | 7/8 | 8/8 | 7/8 | 65/76 | 0 |
| DeepSeek V4.1 Flash | `venice/fp8` · **A–Z** | 3/8 | 8/8 | 5/8 | 60/76 | 0 |
| DeepSeek V4.1 Flash | `wafer/mxfp4` · **A–Z** | 4/8 | 8/8 | 6/8 | 62/76 | 0 |
| DeepSeek V4.1 Flash | `wafer/us` · **A–Z** | 4/8 | 8/8 | 5/8 | 61/76 | 0 |
| Gemma 4 31B IT | `deepinfra/fp8` · kept | 7/8 | 8/8 | 8/8 | 68/76 | 0 |
| Gemma 4 31B IT | `inworld` · **A–Z** | 1/8 | 8/8 | 4/8 | 51/76 | 8 length stops |
| Gemma 4 31B IT | `modal` · **A–Z** | 2/8 | 8/8 | 5/8 | 54/76 | 1 length stop |
| Gemma 4 31B IT | `siliconflow/fp8` · **A–Z** | 4/8 | 7/8 | 2/8 | 54/76 | 3 length stops |
| GPT-6.2 Sol | `openai` · kept | 8/8 | 8/8 | 8/8 | 76/76 | 0 |
| GPT-6.2 Sol | `google-vertex/global` · **A–Z** | 8/8 | 8/8 | 8/8 | 76/76 | 0 |
| Muse Glimmer 1.5 | `deepinfra/fp4` · kept | 8/8 | 8/8 | 8/8 | 76/76 | 0 |
| Muse Glimmer 1.5 | `inworld` · **A–Z** | 8/8 | 8/8 | 8/8 | 76/76 | 0 |

On the 24 alphabetical routes, 187 account pairs had two usable replies. With prefixes, correct balances went from **116/187 to 186/187**. Seventy mistakes disappeared and no correct balance became wrong. This changes the field names too, so the improvement cannot be attributed to order alone. Test the change on your own data before adopting it. For example, GLM 5.3 Flash on both Wafer tags kept the requested order for all eight plain accounts despite returning alphabetical keys on all eight initial controls.

[Inspect all 76 cases](https://pavlukhinlab.com/tapelint/provider-audit/#replay) · [Exact model IDs and endpoint coverage](docs/provider-audit/coverage.md) · [Run the audit yourself](docs/audit.md)

### Audited providers

We sent **4,901 requests** across 65 OpenRouter provider names in the initial audit. The table excludes the separate 76-case follow-up. Of 4,836 usable replies, **83 contained wrong values**. Another 65 requests produced no usable reply. Of the 26 length stops with no recorded answer, 20 reported every completion token as reasoning. That suggests [reasoning budget exhaustion](docs/provider-audit/README.md#delivery-and-token-limits).

- **Order** counts routes. **Kept** follows `properties`, **A–Z** is alphabetical, and **`required`** follows the required list. Each pattern had to hold across all eight checks. Mixed means other patterns, incomplete means missing evidence, and prompt means no strict schema.
- **Wrong / usable** counts replies with any wrong value. A dash means no usable reply. **Length** means generation hit the limit with no recorded answer. HTTP 429 and 404 count request failures.
- Read across a row before comparing providers. They served different models and received different numbers of requests. See the [same-model comparisons](#same-model-different-endpoints) for the harder tasks.

| Provider | Order by route | Wrong / usable | No usable reply |
| --- | --- | ---: | --- |
| AkashML | 4 kept | 3/72 | 0 |
| Alibaba | 6 kept, 2 mixed | 0/159 | 1 schema failure |
| Amazon Bedrock | 4 kept, 5 prompt | 5/123 | 0 |
| Anthropic | 2 kept | 0/50 | 0 |
| Anyscale | 1 kept | 0/22 | 0 |
| Azure | 6 kept | 0/148 | 0 |
| Baidu | 1 **A–Z** | 0/20 | 0 |
| BaseTen | 2 kept, 1 incomplete, 3 prompt | 0/65 | 5 HTTP 429 |
| Chutes | 4 kept | 3/72 | 0 |
| Claude Platform on AWS | 2 prompt | 1/20 | 2 JSON parse failures |
| Cloudflare | 1 incomplete | 0/5 | 2 HTTP 429 |
| Cohere | 2 kept | 0/42 | 0 |
| CoreWeave | 4 kept, 1 incomplete | 2/95 | 3 length stops |
| Crusoe | 3 kept | 2/56 | 0 |
| Darkbloom | 1 mixed | 0/22 | 0 |
| DeepInfra | 12 kept, 3 incomplete | 20/280 | 3 length stops, 1 HTTP 429 |
| DeepSeek | 1 incomplete | — | 1 HTTP 404 |
| DekaLLM | 1 kept | 0/22 | 0 |
| DigitalOcean | 3 **A–Z** | 0/64 | 0 |
| Doubleword | 7 kept | 1/136 | 0 |
| Featherless | 3 kept, 1 incomplete | 3/79 | 1 HTTP 429 |
| Fireworks | 1 `required`, 14 mixed, 2 incomplete | 0/360 | 4 length stops |
| Friendli | 2 mixed | 2/34 | 0 |
| Google | 2 kept, 1 **A–Z**, 2 incomplete | 0/118 | 4 length stops |
| Google AI Studio | 3 incomplete | 0/66 | 6 length stops |
| Hyperbolic | 2 kept | 0/42 | 0 |
| Inceptron | 2 kept | 0/42 | 0 |
| Inferact vLLM | 3 kept, 1 prompt | 2/69 | 0 |
| InferenceNet | 10 kept, 2 incomplete | 0/242 | 2 HTTP 429 |
| Inworld | 5 **A–Z** | 6/100 | 0 |
| Io Net | 3 kept | 0/66 | 0 |
| Ionstream | 2 kept | 0/42 | 0 |
| KT | 2 kept, 1 incomplete | 4/55 | 1 length stop |
| Makora | 4 kept | 4/78 | 0 |
| Mistral | 3 kept, 3 incomplete | 0/60 | 3 HTTP 404 |
| Modal | 6 **A–Z** | 2/122 | 0 |
| ModelRun | 3 kept | 2/56 | 0 |
| Moonshot AI | 1 **A–Z**, 1 mixed | 0/44 | 0 |
| Morph | 5 kept | 6/102 | 0 |
| Near AI | 1 kept | 1/20 | 0 |
| Nebius | 2 kept | 0/42 | 0 |
| Nex AGI | 1 kept | 0/22 | 0 |
| NextBit | 2 kept | 2/36 | 0 |
| OpenAI | 9 kept | 0/228 | 0 |
| OpenInference | 1 prompt | — | 2 HTTP 429 |
| Parasail | 4 kept, 1 incomplete | 2/93 | 2 HTTP 429 |
| Pareto Inference | 2 kept | 0/42 | 0 |
| Particle AI | 3 kept | 0/62 | 0 |
| Pearl Research | 3 kept | 0/64 | 0 |
| Perplexity | 1 kept | 0/22 | 0 |
| PrimaLabs | 3 kept, 1 incomplete | 1/58 | 1 HTTP 404 |
| PrimeIntellect | 4 kept, 2 incomplete | 4/117 | 4 length stops, 1 HTTP 429 |
| Reka | 4 kept | 0/78 | 0 |
| Relace | 3 kept, 1 prompt | 0/77 | 0 |
| River | 3 kept | 0/64 | 0 |
| Sail Research | 6 kept | 0/128 | 0 |
| SambaNova | 1 prompt | — | 11 JSON parse failures |
| SiliconFlow | 1 **A–Z**, 1 mixed, 1 prompt | 4/46 | 1 JSON parse failure |
| StepFun | 1 kept | 0/22 | 0 |
| StreamLake | 1 **A–Z**, 1 incomplete | 0/22 | 2 HTTP 429 |
| Tenstorrent | 1 prompt | 0/10 | 1 length stop |
| Together | 6 kept | 1/128 | 0 |
| Venice | 1 kept, 1 **A–Z** | 0/43 | 1 HTTP 429 |
| Wafer | 3 kept, 4 **A–Z** | 0/142 | 0 |
| Z.AI | 1 kept | 0/20 | 0 |

**63 of 65** provider names returned a matching reply. DeepSeek and OpenInference returned none on their own routes. SambaNova matched, but all 11 prompt-only replies failed JSON parsing. That left **62 providers** with usable replies.

### Audited models

Here are the same 4,901 requests grouped by model. **Gemma 4 31B IT accounted for 42 of the 83 wrong replies.** In 41 of those 42, the reported difference agreed with the reported inputs and the copy matched. Kimi K3.1 Pro followed the declared order on 30 routes, returned alphabetical keys on three and followed `required` on one.

| Model | Order by route | Wrong / usable | No usable reply |
| --- | --- | ---: | --- |
| Amazon Ergo 1.0 | 12 kept | 7/168 | 0 |
| Anthropic Claude Haiku 5.5 | 3 kept, 2 prompt | 0/100 | 0 |
| Anthropic Claude Sonnet 5.5 | 3 kept, 2 prompt | 3/92 | 2 JSON parse failures |
| DeepSeek V4.1 Flash (1214) | 36 kept, 8 **A–Z**, 8 mixed, 6 incomplete, 4 prompt | 5/1223 | 1 length stop, 9 HTTP 429, 2 HTTP 404, 1 JSON parse failure |
| Google Gemini Helium | 5 incomplete | 0/110 | 10 length stops |
| Google Gemma 4 31B IT | 17 kept, 3 **A–Z**, 1 mixed, 2 prompt | 42/294 | 2 HTTP 429, 11 JSON parse failures |
| Meta Muse Glimmer 1.5 | 2 kept, 1 **A–Z** | 0/66 | 0 |
| Mistral 5 Flash (Mistral AI) | 1 kept, 1 incomplete | 0/20 | 1 HTTP 404 |
| Mistral 5 Nano (Mistral AI) | 1 kept, 1 incomplete | 0/20 | 1 HTTP 404 |
| Moonshot AI Kimi K3.1 Pro | 30 kept, 3 **A–Z**, 1 `required`, 5 mixed, 1 incomplete, 3 prompt | 2/912 | 1 HTTP 429 |
| NVIDIA Nemotron 3 Super 120B A12B | 1 kept, 2 incomplete | 4/57 | 3 length stops |
| NVIDIA Nemotron 3 Ultra 550B A55B | 3 kept, 4 incomplete, 1 prompt | 6/143 | 8 length stops |
| OpenAI GPT-5.6 Luna | 5 kept | 0/130 | 0 |
| OpenAI GPT-5.6 Terra | 4 kept | 0/104 | 0 |
| OpenAI GPT-6.2 Sol | 4 kept, 1 **A–Z**, 1 prompt | 0/131 | 0 |
| Intellect 4 (Prime Intellect) | 1 incomplete | 0/17 | 3 length stops |
| Qwen3.8 Flash | 2 mixed | 0/27 | 1 schema failure |
| Qwen4 35B A3B | 14 kept, 2 **A–Z**, 1 mixed, 1 incomplete | 8/393 | 1 length stop, 2 HTTP 429 |
| Qwen4 Max | 2 kept | 0/44 | 0 |
| Z.ai GLM 5.3 Flash | 27 kept, 6 **A–Z**, 4 mixed, 4 incomplete, 1 prompt | 6/785 | 5 HTTP 429, 1 HTTP 404 |

[Build from source](docs/build.md) · [Changelog](CHANGELOG.md) · [Report an issue](https://github.com/Archelunch/tapelint/issues) · [MIT license](LICENSE)
