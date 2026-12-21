# Test a schema on your own data

A receipt shows a subtotal of 1,200 cents and tax of 85 cents. Your model returns 1,200, 80 and 1,280. The answer validates and the numbers add up. The customer is still charged the wrong amount.

To find out whether changing field order helps, send the same receipts with each schema. Check the copied fields against the source, check the calculation separately and compare the same cases. Keep the original reply so you can test a new rule without buying another completion.

## Start with a saved example

From the checkout, run the following commands. Neither sends any traffic.

```sh
tapelint eval --suite invoices --records examples/suites/invoices.jsonl
tapelint eval --suite invoices --records examples/suites/invoices.jsonl --format json
```

Look at `rows[0].checks`. The sum passes and the reference fails. Compare `summary` with `comparisons`. The alphabetical version fixes one answer and breaks another. The four examples illustrate the report and are too few for a recommendation.

## Choose how to get replies

| Starting point | How to run |
| --- | --- |
| A model client, application or custom server | Give `run` a prediction function. It receives the task, including its rendered prompt and ordered schema. |
| A local or hosted API | [Preview the actual requests](providers.md), then approve the run. The CLI, Python and Node share the Rust adapters. |
| Saved experiment receipts | Use `--records` or `run` with `records`. Reuse a reference or change the checks offline. |
| Existing logs with attempts and retries | [Capture and replay](first-run.md) the attempts, including failed ones. |
| An agent | [Plan, score and run](agents.md) through MCP. The host controls local execution. |

Callbacks are ordinary trusted application code. They may call a paid service immediately. Tapelint's adapter approvals and budget controls apply only to its built-in transports. A saved configuration contains data and declared checks. It cannot import or execute a function.

## Write a dataset

Save one example per line as `cases.jsonl`.

```jsonl
{"id":"a","input":{"sku":"S","count":3},"expected":{"sku":"S","count":3}}
{"id":"b","input":{"sku":"T","count":0},"expected":{"sku":"T","count":0}}
```

Save the shared settings as `experiment.json`. You can also embed a `dataset` array inside this file.

```json
{
  "version": 1,
  "prompt": "Extract the sku and count from {input}.",
  "schema": {
    "type": "object",
    "properties": {"sku": {"type": "string"}, "count": {"type": "integer"}},
    "required": ["sku", "count"],
    "additionalProperties": false
  },
  "variants": ["original", "alphabetical"],
  "checks": ["full", {"name":"copied","op":"input","path":"/sku","from":"/sku"}],
  "policy": {"confidence":0.95,"min_cases":20,"min_gain":0.02}
}
```

```sh
tapelint eval cases.jsonl --config experiment.json
tapelint eval cases.jsonl --config experiment.json --repeats 3 --provider provider.json
```

The first command plans four predictions. After [creating a profile](providers.md), the second previews twelve requests. Only the template and schema enter the built-in request body after rendering. Keep references outside the input, prompt and schema. Plans contain the input. Treat plans, receipts and reports as private.

- Each example needs a stable, unique `id` and an `input` or a `prompt`. A row can override `prompt`, `schema` and `targets`. Each literal `{input}` expands to the input string or compact JSON. Without a template, the input becomes the prompt.
- `expected` holds the complete reference value. Omission means unlabeled. Explicit JSON null is a reference. Set `targets` to an array of JSON Pointers such as `["/count"]` to measure selected fields separately. A row can specify a `balance` pointer to a ledger.
- CLI options `--schema FILE`, `--prompt TEXT`, `--variants original,reverse`, `--answer-fields count`, `--checks full,target` and `--repeats N` replace shared settings. A positional JSONL file replaces the dataset. Row overrides still take precedence.
- Start from [invoices, support, inventory, stock or ledger](../crates/tapelint-eval/suites/) with `--suite` or `suite(name)`. Each SDK call returns a fresh copy. Edit the data, template, scoring rules or variants. The same JSON configuration works across languages.

## Use your own application

These small predictors exercise only the plumbing. Replace them with your client. Keep the raw JSON string as returned. Serializing a parsed object can erase ordering, malformed JSON and duplicate keys.

### Python

```python
import json
import tapelint as tl

config = dict(
    dataset=[{"id": "one", "input": {"sku": "S", "count": 3},
              "expected": {"sku": "S", "count": 3}}],
    schema={"type": "object", "properties": {"sku": {"type": "string"},
                                             "count": {"type": "integer"}}},
    variants=["original", "reverse"],
)
result = tl.run(**config, predict=lambda task: json.dumps(task["input"]),
                scorers={"nonempty": lambda task, a: bool(a.get("raw"))},
                keep_records=True)
assert result["passed"]
assert tl.compare_runs(result["records"], result["records"], **config)["passed"]
```

Pass a Pydantic model class as the shared `schema` to use its `model_json_schema()`. Pass a JSONL `Path`, JSONL text or decoded rows as `dataset`. Use `await tl.arun(..., predict=async_function)` for asynchronous predictions. `tl.plan(**config, provider=profile)` returns a preview. An approved call uses `tl.run(**config, provider=profile, approve=token)`. `tl.detect(profile)` previews a separate capability check.

### JavaScript and TypeScript

```js
import { plan, run, compareRuns } from "tapelint";

const config = {
  dataset: [{id: "one", input: {count: 3}, expected: {count: 3}}],
  schema: {type: "object", properties: {count: {type: "integer"}}}
};
const report = await run({
  ...config, keep_records: true,
  predict: async task => JSON.stringify(task.input),
  scorers: {nonempty: (task, attempt) => Boolean(attempt.raw)}
});
console.log(plan(config).calls, report.passed);
console.log(compareRuns(config, report.records, report.records).passed);
```

Use an ordered JSON Schema object or your framework's schema export. In TypeScript, `satisfies Experiment` preserves literal variant names. Use `plan({...config, provider})` to review and `await run({...config, provider, approve: token})` to dispatch. Use `await detect(provider)` to preview and `await detect(provider, {approve: token})` to check a local server. The fetch hook and direct JSONL scoring preserve wire order in Rust. JavaScript objects enumerate integer-like keys in numeric order. For such schemas, use the CLI when creating plans or exporting records. Use the CLI for numbers outside JavaScript’s safe range.

### Rust

```rust
use serde_json::json;
use tapelint_eval::experiment::Experiment;

let exp = Experiment::new(&json!({
    "dataset":[{"id":"one","input":{"count":3},"expected":{"count":3}}],
    "schema":{"type":"object"}
})).unwrap();
let receipts = exp.predict(|task| Ok(json!(task["input"].to_string()))).unwrap();
let report = exp.score_with(&receipts, |_, record| {
    Ok(json!({"nonempty":record.attempt.raw.is_some()}))
}).unwrap();
assert_eq!(report["passed"], true);
```

Use `exp.run(predict)` for one step or iterate `exp.plan()["tasks"]` in an async runtime. For a built-in provider, use `tapelint_probe::inference::Run::new(&exp, &profile)`, `run.preview(tapelint_probe::doctor::now())` and `run.execute(token).await`. Score the returned `receipts` using `exp.score`. The offline evaluator has no networking dependency.

### Preserve what the framework actually sent

A predictor can return a raw string or an [attempt](evaluation.md) containing `raw`, `request`, model, usage, finish reason and `application`. For example, capture a successful Chat Completions envelope before your parser runs.

```python
attempt = tl.capture_response("openai", envelope, request=outgoing_body,
                              application=parsed_value)
```

Use `captureResponse(kind, envelope, {request, application})` in Node or `tapelint_probe::inference::capture(kind, &envelope)` in Rust. The helpers accept a single visible text completion in the [supported response formats](providers.md). Use `responses` for a non-streaming Responses API text reply. For tools or streaming, capture the original text at the application boundary. Exclude credentials and headers. See [PydanticAI, DSPy and Ax](first-run.md) for framework boundaries and retries.

## Change the schema or scoring

The first variant is the baseline. The default is `["original"]`. Other choices are `alphabetical`, `reverse`, `inputs_first` and `answer_first`. For the last two, declare `answer_fields`, such as `["total"]`. Only property order changes. Field meaning, required keys and constraints stay fixed. The runner never edits your model class.

Use a named object for finer control.

```json
[
  "original",
  {"name":"inside","path":"/properties/item","mode":"reverse"},
  {"name":"explicit","order":["item","total"]},
  {"name":"bounded","path":"/properties/total","schema":{"type":"integer","minimum":0}}
]
```

A path addresses a schema node. An omitted path addresses the root. Explicit order must list every property exactly once. A replacement schema can change the accepted values. Each reference must still validate. Generate more variants in your own code and supply them as named schemas. `repeats` sets the number of independent predictions per case and variant. `seed` rotates the cyclic dispatch schedule. A provider sampling seed is separate.

Delivery and schema validity are always required. All selected checks must pass. Without explicit checks the evaluator uses `schema` and adds `full` if any reference is present. An unavailable check stays unknown. Failure of delivery or validation fails the row.

| Check | What passes |
| --- | --- |
| `full`, `target` | Match the whole reference or only the declared pointers |
| `application`, `application_target` | Match the value consumed by the application to the reference or its targets |
| `order` | Observed key order agrees at the measured paths. Inspect `trace.basis` to see where the requested order came from. |
| `balance` | Each ledger row balances under the [ledger rule](evaluation.md) |
| `present`, `equals`, `one_of` | Output `path` exists, matches `value` or belongs to `values` |
| `input`, `copy` | Output `path` equals `from` in the original input or the output respectively |
| `range` | Integer lies between `min` and `max` inclusive |
| `sum`, `difference`, `product` | Integer at `path` matches the operation on two output pointers in `args` |

The last four rows use objects with `name`, `op` and `path`. For example, `{"name":"net","op":"difference","path":"/net","args":["/gross","/fee"]}`. Use trusted host scorers for other rules. Each must return a boolean. Version your scorer code and supply it again during replay. Reports name the declared and custom checks. Receipts contain predictions, so changing checks can change the result.

## Read and compare results

Every receipt contains `slot`, `key` and `attempt`. The key binds the prediction to its task, including case ID, position, input, prompt, replicate and ordered schema. It detects accidental reuse after edits. It does not authenticate a response. Use `keep_records` in the SDKs or `--save` on approved CLI runs. Missing slots remain visible. Duplicates, changed tasks and retry indices are rejected. Use [replay](evaluation.md) for retries.

1. Compare schema variants within a run. Inspect `rows` for diagnosis and `summary` for counts and costs. `comparisons` reports paired gains and losses, missing pairs and [confidence bounds](statistics.md). A schema recommendation needs evidence that the intended schemas reached the request and that recorded conditions matched. An observed key order alone cannot identify which layer changed it.
2. Compare two runs of one fixed plan. Use `tapelint eval --config experiment.json cases.jsonl --baseline before.jsonl --records after.jsonl`, `compare_runs` in Python or Rust, or `compareRuns` in Node. Each schema gets its own comparison under the same declarative rules. This measures the whole change between runs. To isolate one factor, vary only that factor. The comparison does not execute custom scorers.
3. In CI, `--strict` fails if any planned result fails or is unknown. With `--baseline` it fails on losses or missing pairs. A statistically inconclusive result can still contain an individual regression. A stopped dispatch exits with code 1. Invalid configurations and approvals exit with code 2.

Use at most 32 variants, 1,000 repeats, 64 declared checks and 50,000 predictions. Split large designs into smaller batches before the 64 MiB expanded limit. Keep each JSONL row and configuration file within 4 MiB. Review [provider limits](providers.md) and [MCP limits](agents.md) separately.

## Replay the same evidence across tools

Keep the configuration alongside saved predictions. A receipt has a slot, task key and attempt. A Study record carries the case definition and can include retries. A batch journal adds reservation and completion events for each provider. Each needs different context to replay safely.

```sh
tapelint inspect examples/suites/invoices.jsonl --suite invoices
tapelint eval --suite invoices --records examples/suites/invoices.jsonl \
  --export-study original.jsonl --variant original
tapelint replay original.jsonl
tapelint compare examples/suites/invoices.jsonl examples/suites/invoices.jsonl --suite invoices
```

Use `--config design.json` for a complete custom configuration. For a separate dataset, use `eval --config design.json cases.jsonl --records run.jsonl`. Add `--profiles profiles.json` to `replay` or `inspect` for a provider journal. All these operations are offline. Use `--format html` for a local report. Store exports privately since they can include prompts, references, request metadata and replies.

| Operation | Python | Node | Rust |
| --- | --- | --- | --- |
| Validate controls | `tl.validate_grader(**cfg)` | `validateGrader(cfg)` | `exp.validate_grader()?` |
| Score receipts or bound Study records | `tl.inspect(rows, config=cfg)` | `inspect(rows, {config: cfg})` | `exp.score(&exp.receipts(&rows)?)?` |
| Export one order | `tl.to_study(rows, config=cfg, variant="original")` | `toStudy(rows, {config: cfg, variant: "original"})` | `exp.study_records(&receipts, Some("original"))?` |
| Compare independent runs | `tl.compare(a, b, config=cfg)` | `compare(a, b, {config: cfg})` | `exp.compare_runs(&a, &b)?` |

Without a variant, the export retains every slot. Use a single variant for standalone Study replay because Study groups retries by ID and replicate. An exported row carries its task key in `attempt.task_key`. The fingerprint in `case.input_ref` pairs equivalent inputs and prompts across variants. Reimporting checks the design, reference and ordered schema. Missing slots stay unknown. For arbitrary application records or multiple attempts use plain `replay` and `compare` without an experiment configuration.

For guidance on validating an evaluation before collecting evidence, see [benchmark design](benchmark.md).
