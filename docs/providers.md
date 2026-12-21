# Evaluate inference endpoints

Use `tapelint eval` to run a dataset through one provider or [compare named configurations](#compare-providers-on-the-same-dataset). A preview is offline. Execution requires a matching approval value. A hosted run also requires a price window, a spending threshold and the selected credentials.

## Start with a local server

Save this as `suite.json`. The expected answer stays in the evaluator. The request includes the rendered prompt and the ordered schema.

```json
{
  "dataset": [
    {"id": "one", "prompt": "Return one JSON object. Set x to 1.", "expected": {"x": 1}}
  ],
  "schema": {
    "type": "object",
    "properties": {"x": {"type": "integer"}},
    "required": ["x"],
    "additionalProperties": false
  }
}
```

Save a profile as `provider.json`. Set the model ID and API base to match your local Chat Completions server.

```json
{
  "kind": "local",
  "model": "my-model",
  "base_url": "http://127.0.0.1:8000/v1",
  "max_tokens": 512,
  "temperature": 0
}
```

Check the destination, body and count before sending anything. Previews and receipts can contain your prompts and data. Keep them private.

```sh
tapelint eval --config suite.json --provider provider.json --format json
```

Copy the preview’s approval value only after reviewing the requests. Use a fresh path for the private receipts.

```sh
tapelint eval --config suite.json --provider provider.json \
  --approve REVIEWED_TOKEN --save receipts.jsonl --format json
```

With `--save`, Tapelint checks approval and credentials before creating the file. It writes each receipt before sending the next request. A write error stops dispatch. After an interruption, keep the complete lines and check the last line for a partial write. An in-flight call may have been billed without a saved receipt.

Replay saved receipts offline with `tapelint eval --config suite.json --records receipts.jsonl --strict`. The JSONL size limits are 4 MiB per line and 64 MiB per run, including newlines. An oversized receipt is reduced to a failure with its slot, task key, timestamp, HTTP status and known cost. Dispatch stops if a row or the batch exceeds the limit, or if less than 512 bytes remain for the next failure receipt.

Approvals bind the provider profile and ordered requests for ten minutes. Reusing an approval during that interval can send another batch. Calls run sequentially with a 60-second timeout per request, no proxies, redirects or automatic retries. The client rejects envelopes larger than 1 MiB. The dispatch loop checks time and remaining budget before each request. A call in progress can finish after the deadline.

## Check capabilities separately

For `kind: "local"` only, preview two requests with `tapelint detect --provider provider.json`. Review its separate approval value, then run `tapelint detect --provider provider.json --approve REVIEWED_TOKEN`. Detection takes no dataset.

1. `GET /models` checks for the configured ID. A missing listing API (404 or 405) still allows the second check. Other HTTP failures halt detection.
2. `POST /chat/completions` tries one synthetic strict-schema response with two keys declared in nonalphabetical order. Inspect `model_match`, `stop`, `strict_json`, `order_preserved` and `usage`. A null observation means the check lacked evidence.

A matching sample cannot prove that a decoder enforces the schema. A loopback address cannot establish where the server forwards traffic. Local profiles accept only canonical HTTP or HTTPS numeric loopback URLs and send no authorization headers. The local cost field is zero by convention. Check any upstream billing separately.

## Choose a hosted profile

Model IDs are service-specific. Use a pinned ID. If a provider returns a distinct versioned name, set `expected_model` to the exact reviewed value. Missing or mismatched attribution makes a normal result unusable and stops dispatch.

| `kind` | Transport and output format | Environment variable |
| --- | --- | --- |
| `openai` | [Chat Completions](https://developers.openai.com/api/docs/guides/structured-outputs) with strict `response_format` and `max_completion_tokens` | `OPENAI_API_KEY` |
| `openrouter` | [Chat Completions](https://openrouter.ai/docs/guides/routing/provider-selection) with required parameters, explicit route and fallback disabled | `OPENROUTER_API_KEY` |
| `anthropic` | [Messages](https://platform.claude.com/docs/en/build-with-claude/structured-outputs) with `output_config.format` | `ANTHROPIC_API_KEY` |
| `gemini` | [generateContent](https://ai.google.dev/api/generate-content) with `generationConfig.responseJsonSchema` and a bare model ID without `models/` | `GEMINI_API_KEY` |
| `compatible` | Chat Completions at a custom HTTPS API base, including a private LAN server with a valid certificate | `TAPELINT_COMPATIBLE_API_KEY` |

The first four destinations are fixed. For `compatible`, set `base_url` to the reviewed API base, for example `https://inference.example.org/v1`. Separately set `TAPELINT_COMPATIBLE_BASE_URL` in the process environment to exactly that value. Use a dedicated bearer key. For a server requiring no credentials, set `"auth": "none"` in the profile. The URL binding is still required. The client appends `/chat/completions`. URLs cannot contain user information, query strings or fragments. Never put keys in the profile, URL or prompt.

For OpenRouter, supply both `provider` (requested routing tag) and `provider_name` (expected display name on the receipt). The two can differ. This example uses fictional identifiers, illustrative reserves and an expired price window. Replace them before execution.

```json
{
  "kind": "openrouter",
  "model": "example/atlas",
  "provider": "east/fast",
  "provider_name": "Example East",
  "max_tokens": 1024,
  "effort": "low",
  "params": {"top_p": 0.95},
  "reserve_micros": 20000,
  "stop_micros": 200000,
  "price_expires": 1700000000
}
```

For a direct service, omit the two routing fields and choose its `kind` and model. Run the same preview and approval commands. A matching display name verifies reported attribution only. For a fixed suite investigating order and dependent fields, use [the route audit](audit.md).

### Settings

- `max_tokens` defaults to 1,024 and accepts 1 through 65,536. Optional `temperature` ranges from 0 to 2, up to 1 for Anthropic.
- Omit `effort` or set it to `default` to leave the service default unchanged. Common levels are `low`, `medium` and `high`. The wire setting is `reasoning_effort` for Chat Completions, `reasoning.effort` for OpenRouter, `output_config.effort` for Anthropic and `thinkingConfig.thinkingLevel` for Gemini.
- `params` accepts numeric sampling controls. Use `top_p` on any adapter, `top_k` except on OpenAI, and `seed`, `frequency_penalty` or `presence_penalty` except on Anthropic. Local, compatible and OpenRouter profiles also accept `min_p`, `typical_p` and `repetition_penalty`. The adapter maps Gemini names to camel case. Unknown fields are rejected.
- Model support varies, including accepted JSON Schema subsets and combinations of sampling parameters. Inspect the exact wire request in the preview. A requested setting cannot establish that the server applied it.

### Spending and evidence

For all hosted profiles, set positive integer `reserve_micros` per call and `stop_micros` per run in millionths of a US dollar. Set `price_expires` to a future Unix timestamp in seconds. Include input, maximum completion, reasoning and request fees in the reserve. No key is read during preview. Missing or stale pricing leaves the approval null.

Reported charges are rounded up per call to a whole millionth. A charge above the reserve stops dispatch. OpenRouter also stops on missing cost. For other hosted adapters an absent charge consumes the full reserve in the dispatch budget and remains unpriced in the evidence. The threshold cannot cap provider charges. Use a dedicated spending-limited key.

The adapters support single, non-streaming text replies. Refusals, delivery failures, malformed envelopes and route mismatches halt the batch. Length stops remain visible for analysis. The capture retains visible response text, usage and selected receipt metadata. Separate reasoning blocks are omitted. Gemini output usage sums reported candidate and thought counts when available. Missing usage stays unknown. See [how to diagnose length stops](evaluation.md#diagnose-a-local-endpoint).

## Compare providers on the same dataset

Use a batch for two endpoints, two configurations of one model, or a longer experiment that may need to resume. Each name identifies a separate run of the **same experiment**. The first profile is the baseline. For example, save this as `profiles.json` to compare two local deployments with the same reported model name.

```json
{
  "current": {
    "kind": "local", "model": "my-model",
    "base_url": "http://127.0.0.1:8000/v1",
    "max_tokens": 512, "temperature": 0
  },
  "candidate": {
    "kind": "local", "model": "my-model",
    "base_url": "http://127.0.0.1:8001/v1",
    "max_tokens": 512, "temperature": 0
  }
}
```

From a checkout, compare both profiles on the invoice suite. The first command previews 24 requests offline. Only the second command dispatches requests. Replace the token after reviewing the plan.

```sh
tapelint eval --suite invoices --profiles profiles.json --concurrency 2 --format json
tapelint eval --suite invoices --profiles profiles.json --concurrency 2 \
  --approve REVIEWED_TOKEN --save run.jsonl --format json
tapelint eval --suite invoices --profiles profiles.json --records run.jsonl --format json
```

Use `--config suite.json` instead of `--suite invoices` for your own experiment. For a comparison of field orders, include `"variants": ["original", "reverse"]` in the experiment and use a schema with at least two properties. With 40 cases, two orders, two profiles and one repeat, review 160 requests. The runner rotates the leading profile on successive tasks. The order of actual arrivals and replies can differ with concurrent calls. A resumed run can use a different concurrency limit. The report shows the last limit used and records changes in `concurrency_history`.

Read `profiles.current.report.comparisons` to see how the schema change performed on the current endpoint. Read `comparisons.candidate.comparisons` to compare endpoints separately for each schema. Check the scope, changed conditions, evidence gaps and individual losses. Changing the model, server and sampling settings together tests that whole configuration. A destination records the requested API URL. It cannot identify an upstream deployment hidden behind the URL. Report metadata includes generation settings and the exact destination without headers or credentials. Keep endpoint names, paths and reports private.

`passed` requires every planned result to pass and no stop. For a multi-profile comparison, `regression_free` requires no losses, unresolved pairs or stops. It can be true when both profiles fail the same case. Interrupted reservations fail this check. A single profile uses the absolute pass rule. `sent` counts started slots including interrupted reservations. A reservation alone cannot prove the server received a request.

### Approval and spending

The Rust entry point is `tapelint_probe::inference::Batch::new(&experiment, &profiles, concurrency, &checkpoint)?`. Start with an empty JSON array. Optionally use `--stop-micros` or chain `.with_stop_micros(Some(limit))?` for an aggregate threshold. Review `.preview(tapelint_probe::doctor::now())`, then supply its approval to `.execute_with_checkpoint(approval, open).await?`. Use `tapelint_probe::inference::report(&experiment, &result)?` for a comparison without raw responses, requests or checkpoint events. For offline scoring, pass `.snapshot()` instead of executing.

- A batch accepts 1–16 profiles, 1–32 concurrent calls across all profiles, up to 50,000 scheduled requests and 64 MiB of expanded requests. The checkpoint has its own 64 MiB limit and a 4 MiB limit per event. Reduce concurrency to one if a server cannot handle overlapping requests or if you need to inspect one failure before any subsequent request starts.
- Each hosted profile retains its own price window, reserve and dispatch threshold. If two profiles share the same billing account, their thresholds add. Set the aggregate threshold to constrain dispatch across them. In-flight requests hold their full reserve. After a response, the reported charge replaces the reservation. Unknown charges keep the full reservation. Neither threshold guarantees a hard billing cap.
- Approval covers the ordered provider profiles, task keys, request bodies, concurrency, aggregate threshold and exact checkpoint prefix. A token expires after ten minutes. Renew by reviewing the remaining calls. An expired price window cannot be extended in an existing batch. Choose a price window covering the planned run. A profile that exceeds its reservation or returns an unpriced OpenRouter response cannot continue on that checkpoint.
- Delivery and identity errors stop the affected profile for the rest of that batch. Replay preserves the stop even on the final slot. Other profiles may continue or resume. To retest a stopped profile, review the failure and start a separate batch. Requests already in flight may still finish and incur charges. A sink failure stops dispatch across the batch. Treat pending requests as potentially billed.

### Recover after an interruption

The journal contains a `start` event before each dispatch and a `finish` event with the captured attempt after a reply. A file sink must persist each complete JSONL line before returning success. On resume it receives the previous journal first, then new events. Write to a **fresh** file. If copying the previous prefix fails, retain the previous checkpoint. For crash recovery use the CLI with `--save` or the Rust helper `tapelint_probe::inference::execute_saved(&batch, approval, path).await?`. Both create a fresh file with owner-only Unix permissions and sync each line. An in-memory result is only available after the call returns.

1. Keep the latest complete journal prefix. If the last write was torn, copy only the complete lines to a fresh private file. Never drop a complete start event. If the most recent prefix is uncertain, reconcile provider billing before sending more requests.
2. Load those events in their original order with the same experiment and ordered profiles. The runner rejects duplicate, reordered or changed events and mismatched assignments. These checks detect accidental edits. Anyone able to rewrite the file can also recompute its checksums, so only use trusted checkpoints.
3. Review the remaining calls, cumulative debit and interrupted count. A start without a finish becomes an interrupted failure, keeps the full reservation and is never automatically resent. Unstarted slots on profiles without a stop remain available. Review and approve the new preview before continuing.
4. Keep one active writer for each batch. Starting from an older checkpoint, reusing an approval on the same prefix or running two copies independently can duplicate calls. The runner has no shared lock or provider-side idempotency guarantee.

For example, to continue the invoice run after a process interruption, preview the remaining calls and use the **new** approval with a fresh output file.

```sh
tapelint eval --suite invoices --profiles profiles.json --concurrency 2 --resume run.jsonl
tapelint eval --suite invoices --profiles profiles.json --concurrency 2 --resume run.jsonl \
  --approve NEW_REVIEWED_TOKEN --save continued.jsonl --format json
```

### Python and TypeScript batches

Use the same ordered mapping of names to profiles as the CLI. Each example previews offline. The function that executes it needs a separately reviewed approval. Use a new save path on each call.

```python
import tapelint as tl

def prepare(profiles, checkpoint=None):
    options = dict(**tl.suite("stock"), providers=profiles,
                   concurrency=2, checkpoint=checkpoint)
    return tl.plan(**options), options

def execute(options, approval, path):
    return tl.run(**options, approve=approval, save=path)
```

```ts
import {plan, run, suite, type Profiles, type Journal} from "tapelint";

function prepare(providers: Profiles, checkpoint: Journal = []) {
  const options = {...suite("stock"), providers, concurrency: 2, checkpoint};
  return {preview: plan(options), options};
}

function execute({options}: ReturnType<typeof prepare>, approve: string, save: string) {
  return run({...options, approve, save});
}
```

For a shared spending threshold add `stop_micros` to the options before preview. Python accepts a journal array, JSONL string or `Path`. Node accepts the array or JSONL text from `load(path)`. Without a save path, only a successful return gives you the journal in `checkpoint`. Inspect a journal offline with `tl.replay(events, config=cfg, providers=profiles)` or `replay(events, {config: cfg, providers})`. Use declarative checks for batches. Custom scoring callbacks run on individual experiments only.

### Compare a profile across dates

Restore a selected profile from a saved journal and its original configuration. Save the private receipts for each date to different paths. This works even when the rest of the provider list changes between dates.

```sh
tapelint eval --suite invoices --profiles profiles.json --records run.jsonl \
  --profile current --export-receipts current.jsonl
tapelint compare yesterday.jsonl current.jsonl --suite invoices
```

Use `tl.profile_receipts(events, config=cfg, providers=profiles, profile="current")` in Python, `profileReceipts(events, {config: cfg, providers, profile: "current"})` in Node or `batch.profile_receipts("current")?` in Rust after restoring the journal. The receipts contain request bodies and original replies. Keep them private. On a resumed run the profile report retains the complete sequence of concurrency settings in the batch field `concurrency_history`.
