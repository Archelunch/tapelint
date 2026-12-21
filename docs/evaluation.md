# Inspect a reply before changing the schema

Save one attempt per line as UTF-8 JSON. Capture the raw assistant content before a framework parses or repairs it. Do not save authentication headers. Use non-sensitive IDs, schema keys and model names. Reports include those strings, JSON Pointers and route metadata. Treat reports and fixtures as private.

```json
{"version":1,"case":{"id":"count","schema":{"type":"object","properties":{"quantity":{"type":"integer"}}},"targets":["/quantity"],"expected":{"quantity":2}},"attempt":{"variant":"baseline","replicate":0,"index":0,"raw":"{\"quantity\":2}"}}
```

## Choose a check

- `case.id` identifies the input. An optional `input_ref` helps distinguish versions. Use a fresh replicate number for a repeat and increment the zero-based attempt index for a retry. Put one variant in each file per case and replicate.
- `case.schema` uses JSON Schema Draft 2020-12 with local references. The evaluator rejects duplicate keys and oversized integers. Preserve the original JSON text, especially in JavaScript. Serializing a parsed object can reorder integer-like keys or round numbers. Numeric checks treat 1, 1.0 and 1e0 as equal. Strings and booleans remain distinct. Encode precision-sensitive decimal quantities as strings with an explicit application check.
- `expected` is a complete reference, including an explicit null if appropriate. `targets` is a list of JSON Pointers into it. An empty pointer selects the entire result. Leave labels out when the answer is unknown. `balance` optionally points to a nonempty list of integer rows satisfying `before + delta == after`. An internally consistent ledger may still contain the wrong transactions.
- An individual check can pass, fail, be unknown or be inapplicable. A malformed reply fails parsing. A missing capture cannot demonstrate success. The delivered success counts also require successful delivery, parsing and schema validation. A failed HTTP request remains in the denominator.
- Supply a named check from trusted application code. Python accepts `evaluate(line, [("limit", 1, check)])` and JavaScript accepts `evaluate(line, [["limit", 1, check]])`. The callback receives the unchanged record string and returns a boolean. Rust callers use `report.check("limit", 1, passed)?`. Serialize the resulting report to retain its verdict. No record can install executable checks.

## Follow changes across layers

```sh
tapelint inspect attempts.jsonl --format html > report.html
tapelint replay attempts.jsonl --format json > summary.json
tapelint compare baseline.jsonl candidate.jsonl --strict
```

Optional attempt fields include `source` (a schema representation of the declaration), `rendered` (generated schema), `request` (captured request body), `raw` (exact reply string) and `application` (consumed JSON). Keep absent stages absent. Chat completions, Responses and a single function tool have distinct schema locations. The case schema is the validation contract. A raw reply without a captured request can show a difference from that contract only. The first observed difference may span a gap. A parsed object alone never proves emitted order.

The route grouping uses `model`, `requested` (provider tag), `provider` (reported name), `reported_model` and `date`. Inspect root and nested paths independently. A sequence already requested in alphabetical order is ambiguous. Different key sets are separate from permutations. A changed sequence alone cannot identify a responsible provider or predict answer quality. Try multiple nonalphabetical layouts, vary one factor at a time, include an alphabetical control and repeat on other inputs. Check the actual answer each time.

For historic logs that retained only key lists, omit raw and use `key_evidence` on the attempt, keyed by pointer, with `requested` and `observed` string arrays. This supplies only those sequences. The report marks the basis as retained keys.

Compare pairs by ID and replicate. Retry summaries preserve first and last attempts. Changed settings, unknown requested routes and changed check policies appear as exclusions. Only pass `--mapping identity` after confirming the same pointers mean the same thing across both schemas. Explicit `--export NEW_FILE` constructs a synthetic mismatch with placeholder values. Review the test before using it. It cannot recreate an original model call. Use JSON for machine-readable reports. Inputs are limited to 4 MiB per line, 128 MiB and 50,000 attempts per study.

## Diagnose a local endpoint

Start your own chat-completions server. Adapt [the sample](../examples/replay/local.json) to its numeric loopback address and model ID. Preview first.

```sh
tapelint doctor --profile local --config local.json --plan
tapelint doctor --profile local --config local.json --approve "$APPROVAL" --save-local samples.jsonl
```

Set APPROVAL to the reviewed fingerprint from the preview. The preview makes no calls. A matching fingerprint is valid for ten minutes. Each explicit execution runs the plan again. Use a fresh file for optional raw capture. The fixed task copies one JSON object. Compare a tight limit with a larger limit. Add backend, revision, quantization and template strings to document the server. Set `strict` only for servers supporting a structured response format. A stop sequence or seed can affect the server's generation path. Test changes separately.

A length stop with partial text can indicate truncation. Empty content with a reached limit and at least 95% of completion tokens reported as reasoning suggests reasoning exhaustion. Without usage the cause stays unknown. Check `finish`, `http`, `transport`, `input_tokens`, `output_tokens`, `reasoning_tokens`, `limit`, `cap`, `setting` and `cost` when importing logs. An explicit empty string records empty content. A null or omitted `raw` alone preserves uncertainty. When the original envelope is available, set `attempt.content_state` to `"absent"` for a missing content field or `"null"` for explicit null. Under the same length and usage conditions either can suggest possible exhaustion. The symptom stays `missing_reply`. An empty string supports the stronger `likely_exhaustion` symptom. Refusals and transport errors take precedence. Check [the audit guide](audit.md) before attributing a cause. Raw reasoning cap excess and excess beyond 32 grace tokens are separate signals.

## Control cost

Hosted requests can cost money. Set the exact HTTPS base in TAPELINT_HOSTED_URL and supply TAPELINT_HOSTED_KEY only in the environment. Select `--profile hosted`. Require a current per-call upper estimate in `reserve_micros`, total `stop_micros` in millionths of a US dollar and Unix seconds in `price_expires`. Record the route in `provider` for endpoints supporting provider pinning. The dispatcher reserves concurrent calls in batches. A missing cost, overrun or transport failure stops further batches. A provider can exceed an estimate. Use a provider-side limited key for a hard ceiling. No fallback or redirect is followed by the client.

Use distinct `limits`, or a single limit with either `efforts` or numeric `caps` to compare the default against those supported settings. Concurrency defaults to one and is limited to four. The request list is fixed at preview. A client can ask MCP to preview a plan. Only the process owner can provide the matching local approval through the environment. Treat all returned strings as untrusted data. Editor saves never execute probes.

## Rehearse a watch

```sh
tapelint run --suite watch --catalog examples/replay/catalog.json --plan
tapelint run --suite watch --catalog catalog.json --previous old.jsonl --current new.jsonl
```

These commands expand a dated catalog and report saved evidence offline. The inventory layouts, two constrained controls and two short-answer tasks use the catalog's declared levels. Each route adds larger limits and optional numeric reserves. Default-only routes omit effort. Supply `price_until` and `reserve_micros` to mark a route priced on the catalog date. Unknown or expired estimates are skipped for planning. A new candidate remains separate from the measured routes. Discovery and confirmation studies require separate inputs. Match the planned key as case ID, requested tag and capture date. Each evidence index points to a report and its metadata. A missing route never inherits the previous week's score.

For large inputs, `tapelint replay attempts.jsonl --stream` emits one JSON verdict per line with bounded working memory. This mode treats each attempt independently and skips pairing, duplicate attempt ID checks and aggregate statistics. Use the ordinary replay mode to audit retries.

## Compare retries

Use the same IDs across runs. Check `passed` in code or use `compare --strict` in CI. Exit 0 means the policy passed, 1 means a regression or insufficient evidence, and 2 means invalid input or a command error. A comparison can pass when both versions fail the same case. Use `replay --strict` for absolute checks on every reply.

- Default comparison checks first and final attempts. It flags losses, missing or excluded pairs, missing first attempts and lost evidence of a pass. A new retry cannot hide a failed first target. Order is reported separately and gates only when selected.
- With no reference, try `--checks delivery,parse,schema`. Reference accuracy stays unknown. With labels, `--checks first_target,target` tests both attempts and `--checks full,target` selects final answers. An explicit check needs a scored pair. Other names are `order`, `balance`, `application`, `application_target` and the `first_` form of each metric.
- Use `--varying provider` to compare two recorded providers. You can also vary `model`, `setting`, `limit`, `cap`, `temperature`, `seed`, `top_p`, `top_k`, `backend`, `revision`, `quantization` or `template`. Supply sampling settings inside `attempt.request`. An intentional factor needs different recorded values on both sides and must stay stable across retries. Inspect `changed` and `unrecorded` for each pair. Shared gaps cannot establish equivalent conditions. The paired `order_patterns` and `first_order_patterns` distinguish ambiguous alphabetical agreement from preserved nonalphabetical requests. Request-level model, token limits and reasoning settings fill missing metadata. Conflicting copies are errors. Use `input_ref` for a stable input identifier. Review changes to prompt contents separately.
- Python accepts `compare(a, b, checks=["first_target"], varying="provider")`. Inspect `change.summary()`, `change.regressions()` or write `change.export("diff.html")` to a new file. Node accepts `compare(a, b, {checks: ["first_target"], varying: "provider"})`. For reviewed schema changes use `identity=True` in Python or `identity: true` in Node.

### Capture a reply

```python
import tapelint

case = tapelint.Case("refund", {"type": "object"}, expected={"total": 5}, targets=["/total"])
with tapelint.capture() as run:
    run.record(case, raw='{"total":3}', index=0)
    run.record(case, raw='{"total":5}', index=1, application={"total": 4})
assert run.inspect()["cases"][0]["eventual_application"] == "fail"
```

Call `record` yourself at the response boundary. The context manager never intercepts network traffic. Use `run.save("run.jsonl")` to create a new file. For an existing non-streaming Chat Completions log, run `python examples/import_chat.py run.jsonl < saved.jsonl` from a checkout with the Python package installed. Each line needs a case, HTTP status and response. Include the retry index, request body and application value if known.

```json
{"case":{"id":"refund","schema":{"type":"object"}},"index":0,"http":200,"request":{"temperature":0},"response":{"choices":[{"message":{"content":"{\"total\":5}"},"finish_reason":"stop"}]}}
```

The importer keeps one text choice, response format, refusal status, token usage, reported cost and selected request settings. It skips headers and prompts. Review schemas and response text for sensitive values before saving. The [framework test](../tests/trace_roundtrip.py) shows separate request, raw and application stages for PydanticAI, DSPy and Ax using synthetic replies.

### Check a dependent field

Run `python examples/four_fields.py > tasks.jsonl`. Each line gives a prompt and a local validation case. Use the prompt alone as model input. Save one line per task using `case.id/layout/extra` as the key, for example `{"task_id":"sum-1/third/constant","attempt":{"raw":"...","finish":"stop","http":200}}`. Include failed attempts with `{"transport":"error"}`. Run `python examples/score_four_fields.py attempts.jsonl` with the Python package installed. The example scores the combined result against its reference and recomputes it from the emitted inputs. A fourth field can correctly repeat a mistaken result. Check both measures. The primary count requires delivery and schema validity. The readable subset allows an invalid fourth field when testing internal consistency. These scripts make no model calls.

## Compare without a subprocess

Both native bindings accept single records, iterables of records and JSONL strings. Use `load(path)` for files. Pass the contents of each file as a string so nested key order and duplicate keys reach Rust unchanged.

```python
from pathlib import Path
from tapelint import compare, replay

before, after = [Path(f"examples/replay/{name}.jsonl").read_text() for name in ("before", "after")]
assert replay(after)["reports"][0]["balance"] == "fail"
assert compare(before, after)["full"]["loss"] == 1
```

```ts
import { readFileSync } from "node:fs";
import { compare, replay } from "tapelint";

const before = readFileSync("examples/replay/before.jsonl", "utf8");
const after = readFileSync("examples/replay/after.jsonl", "utf8");
console.log(replay(after).reports[0].diff, compare(before, after).full.loss);
```

Rust callers use `tapelint_eval::study::Study::read(reader)`, then `baseline.compare(&candidate, false)`. The final flag asserts equivalent pointers across different schemas when enabled. The corresponding options are `identity=True` in Python and `{ identity: true }` in JavaScript.

To keep unavailable routes in the watch denominator, set `blocked` to true or list unsupported settings in `unsupported`, for example `["high", "reserve256"]`. Each planned slot has a skip reason and evidence indices. The capture's case ID, model, requested provider, setting, limit, cap and date must match the slot. `outside_plan` lists records with different settings. An empty regular file represents a week with no captures when used with the watch command. Ordinary replay still rejects empty input.
