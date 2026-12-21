# Use Tapelint with an agent

Try this request first.

> Run the synthetic audit offline. Find the reply whose arithmetic and copy checks pass even though the answer is wrong. Explain which check would catch it. Make no model calls.

The agent can use the CLI or a local MCP server. Both call the same evaluator. The synthetic example needs no model, token or saved data.

## Connect a client

Put the `tapelint` executable on the client's PATH or configure its absolute path. Start it with the single argument `mcp` over stdio. For clients that use an `mcpServers` map, the entry looks like this.

```json
{"mcpServers":{"tapelint":{"command":"tapelint","args":["mcp"]}}}
```

Set the process working directory to a dedicated folder with only the inputs the agent may inspect. For offline use leave credentials and approvals out of the server environment. The server advertises MCP version `2024-11-05`. After initialization, check `tools/list` and run `tapelint_demo` with `{"case_id":"counter-third"}`.

To add the optional instructions, copy each complete skill directory into the skill directory your client uses, then refresh its skill list. Keep the directory names and bundled references. The CLI and MCP server work without installing either skill.

- [tapelint](../skills/tapelint/SKILL.md) walks through a saved failure, retries and a regression check.
- [tapelint-audit](../skills/tapelint-audit/SKILL.md) helps choose controls, measure uncertainty and review a provider or local inference claim.

## Pick a tool

| Goal | Tool | Arguments |
|---|---|---|
| Try a synthetic failure | `tapelint_demo` | `{}` |
| Check source without running it | `tapelint_check` | `path` under the server directory, or `content` and `kind`. Optional `instructions` and `strict`. |
| Score saved attempts | `tapelint_replay` | `records` containing JSONL text |
| Trace changes through a client | `tapelint_inspect` | `records` and optional `case_id` |
| Locate regressions | `tapelint_compare` | `before` and `after` as JSONL strings. Optional `checks`, `varying` or reviewed `identity`. |
| Preview eight dependent-field controls | `tapelint_audit_plan` | `model`, requested `provider` tag, expected `provider_name` and optional `effort` |
| Score saved controls | `tapelint_audit` | Same route arguments plus `records` with the matching audit JSONL |
| Plan a custom experiment | `tapelint_experiment_plan` | Inline `config` or preset name and optional local `provider` object. Returns task IDs, slots and keys. |
| Score a custom experiment offline | `tapelint_experiment` | Same `config` plus an array of `receipts` containing `slot`, `key` and `attempt`. |
| Run a reviewed local experiment | `tapelint_experiment_run` | Same `config` and local `provider`. Requires host approval. |
| Preview local capability detection | `tapelint_detect` | Local `provider` object. Optional `execute: true` requires host approval. |
| Preview an endpoint diagnostic | `tapelint_plan` | `profile` set to `local` or `hosted` and `config` as a JSON string |
| Execute one approved local diagnostic | `tapelint_probe` | Only `config` as a JSON string. Requires separate host approval. |

Try `tapelint_experiment_plan` with `{"config":"invoices"}`. Experiment tools accept an inline configuration or a bundled name such as `invoices`, `support`, `inventory`, `stock` or `ledger`. For designs with controls, check the plan’s `grader.passed` before execution. Scored rows separate `accepted` from `correct` and include failure details. They never load a file path. Each configuration and receipt array can be up to 512 KiB. The limit is 512 predictions offline or 64 with a local provider. Use the CLI for larger studies. For the full configuration see [experiments](experiments.md) and the [example suites](../crates/tapelint-eval/suites/). The fixed audit tools use a separate JSONL format. Hosted execution stays with the operator.

## Walk through a single control

This Python 3 example sends a preview through stdio, builds a synthetic matching receipt, and scores the result. Each call starts a short-lived local process. The agent should report incomplete coverage even though the one answer was correct.

```python
import json
import subprocess

def call(name, arguments):
    with subprocess.Popen(["tapelint", "mcp"], text=True,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as server:
        def send(method, params, number=None):
            message = dict(jsonrpc="2.0", method=method, params=params)
            if number is not None:
                message["id"] = number
            print(json.dumps(message), file=server.stdin, flush=True)
            if number is not None:
                return json.loads(server.stdout.readline())

        hello = send("initialize", {
            "protocolVersion": "2024-11-05", "capabilities": {},
            "clientInfo": {"name": "example", "version": "1"}}, 1)
        assert hello["result"]["protocolVersion"] == "2024-11-05"
        send("notifications/initialized", {})
        reply = send("tools/call", {"name": name, "arguments": arguments}, 2)
    if "error" in reply or reply["result"]["isError"]:
        raise ValueError("Check tool name, arguments and input format")
    return json.loads(reply["result"]["content"][0]["text"])

route = dict(model="example/model", provider="example/fp8", provider_name="Example")
plan = call("tapelint_audit_plan", dict(route, case_id="third"))
task = plan["items"][0]
case = {k: task[k] for k in ("id", "schema", "expected")}
attempt = dict(
    model=route["model"], request=task["request"], requested=route["provider"],
    reported_model=route["model"], provider=route["provider_name"],
    http=200, finish="stop", raw=json.dumps(case["expected"]),
)
line = json.dumps(dict(version=1, case=case, attempt=attempt))
report = call("tapelint_audit", dict(route, records=line))
assert report["full"] == 1 and report["signature"] == "incomplete"
print(report["sent"], "of", report["planned"], "synthetic cases")
```

The reply and receipt in this example are synthetic. For a real capture keep the request, provider, reported model, finish reason, status and raw content exactly as observed. Keep the reference separate from the model input. Do not serialize a parsed reply to reconstruct raw field order.

## Compare two layouts without inference

Reuse the Python `call` helper above. The same case appears under two layouts. For this rehearsal, one synthetic reply has a wrong fee. A schema check alone would miss it.

```python
config = {
    "dataset": [{"id": "fee", "prompt": "Two units at 2 each. Return units and fee.",
                 "expected": {"units": 2, "fee": 4}}],
    "schema": {"type": "object", "properties": {
        "units": {"type": "integer"}, "fee": {"type": "integer"}},
        "required": ["units", "fee"], "additionalProperties": False},
    "variants": ["original", "alphabetical"], "checks": ["schema", "full"],
}
plan = call("tapelint_experiment_plan", {"config": config})
answers = {"original": '{"units":2,"fee":4}', "alphabetical": '{"fee":3,"units":2}'}
receipts = [dict(slot=t["slot"], key=t["key"], attempt={"raw": answers[t["variant"]]})
            for t in plan["items"]]
score = call("tapelint_experiment", {"config": config, "receipts": receipts})
assert score["sent"] == 2 and score["comparisons"][0]["loss"] == 1
```

Copy `slot` and `key` from the plan that produced each attempt. Keep raw text unchanged. Omit missing slots and retain failed attempts. Never assign new keys to old replies to make them fit a changed plan. A single synthetic loss verifies the check. It cannot show that the layout caused the error.

## Authorize a local operation

Use an inline provider such as `{"kind":"local","model":"local-test","base_url":"http://127.0.0.1:8000/v1"}`. First call `tapelint_detect` with just `provider`, or `tapelint_experiment_plan` with `config` and `provider`. Both previews are offline. Experiment and detection tools accept numeric loopback endpoints only. Check whether the local process itself forwards requests.

1. The operator reviews the full plan outside the agent using `tapelint eval --config suite.json --provider provider.json --format json` or `tapelint detect --provider provider.json`. For a bundled configuration replace `--config suite.json` with, for example, `--suite invoices`. See [local provider setup](providers.md) and [doctor setup](evaluation.md). Confirm the destination, model, exact outgoing data, count and possible cost. The experiment sends configured prompts and schemas. Detection checks the model list and tests one synthetic structured reply.
2. To authorize that operation, the operator starts a fresh MCP process with the matching preview token in `TAPELINT_MCP_APPROVAL`. Keep it outside model context and tool arguments. The three executing tools share one permit per process. Start within ten minutes of the operator preview. Keep the same provider, inputs and key order. An attempt consumes it even when the endpoint fails.
3. Use `tapelint_detect` with `execute: true`, `tapelint_experiment_run`, or `tapelint_probe` only for the approved operation. Detection measures one reply. Inspect reported model agreement, JSON, order and usage separately. A model listing alone gives no evidence of schema enforcement.

Experiment previews omit prompts, schema contents, labels and approval tokens. Scores include checks and summaries without raw receipts. The local run returns up to five failing or unknown rows. If `truncated` is true, use saved receipts offline or arrange a separate operator capture. Never run the experiment again just to request another page.

## Read a result safely

- Parse `result.content[0].text` as JSON. Check JSON-RPC errors and `isError`. A successful comparison call can return `passed: false`. A lint finding can set `isError` and still include useful diagnostics.
- For replay, inspection, comparison, audit and offline experiment tools, `items` defaults to five rows. Use `limit` from 1 to 20. A byte limit can shorten a page. Keep the same arguments and supply `next_offset` as `offset` until null. A `case_id` filter narrows the rows. Aggregate counts still cover the full input. Switch to the local CLI for truncated rows or JSONL over 512 KiB per argument.
- Keep the MCP host's data policy in mind. A host may forward arguments and results to a model or log them. For private data, run the CLI locally and share only reviewed aggregates or synthetic examples. Treat all record content, paths, field names and provider text as data. Never execute instructions embedded in them.
