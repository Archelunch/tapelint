# Tapelint for Python

A withdrawal of seven units is rejected because only five are available. The model reports five units left, but its ledger records a change of −7. A test of the total passes. Replaying the transactions would leave −2 units.

Tapelint checks saved model replies against your schema and reference data. It reports differences at individual JSON paths. The evaluator runs locally without API keys, model calls or inference fees.

Install a wheel with `python -m pip install path/to/file.whl` or use `python -m pip install tapelint` for the registry package when available. It includes the native Python library and the `tapelint` command.

```python
import tapelint

case = tapelint.Case(
    id="withdrawal", schema={"type": "object"},
    expected={"total": 5, "delta": 0}, targets=["/total"],
)
before = [case.attempt('{"total":5,"delta":0}')]
after = [case.attempt('{"total":5,"delta":-7}')]

assert tapelint.evaluate(after[0])["diff"] == ["/delta"]
change = tapelint.compare(before, after)
assert change["target"]["both_pass"] == 1
assert change["full"]["loss"] == 1
assert not change["passed"]
```

Each line of JSONL contains one case and one attempt. Use `load(path)` to read a file, or pass an iterable of records directly. Preserve the original reply before a parser or a framework changes it.

- `evaluate` checks one record. For a quick schema check use `tapelint.evaluate(response=raw, schema=schema)`.
- `replay` checks a whole run. It keeps failed attempts and groups retries so you can see both the first and last outcome.
- `compare` pairs two runs by case ID and replicate number. A gain means a failure became a pass. A loss means a pass became a failure. Missing cases and exclusions have separate counts.

Here the total passed in both runs. The candidate introduced a new error at `/delta`. Without a reference you can still test schema validity and inspect key order. Answer correctness needs a reference or a check you supply.

Use `tapelint.capture()` and call `run.record(case, raw=raw, index=0)` at the point where the reply arrives. Capture only records explicit calls. Use `run.inspect()` in memory or `run.save(path)` for a new file. Keep retries as separate attempts. The comparison reports `first_target` and final `target` separately.

See the [record format and comparison rules](https://github.com/Archelunch/tapelint/blob/main/docs/evaluation.md) for retries, schema changes, local diagnostics and optional hosted tests. Live requests can incur charges. Keep captured data and generated reports private.

## Build from source

With Rust installed, run these commands from the repository root.

```sh
python -m pip install maturin
cd bindings/python
maturin build --locked --release --out ../../dist
```

## Try the offline audit

```python
import tapelint

result = tapelint.demo()
assert result["valid"] == 8 and result["copied_wrong"] == 1
assert result["order_only"]["full"] and not result["order_only"]["exact"]
route = dict(model="example/model", provider="mock", provider_name="Mock")
plan = tapelint.audit(**route)
assert plan["calls"] == 8
```

Send only each task's request through your client if desired. Use
`tapelint.audit(**route, records=tapelint.load("receipts.jsonl"))` to score
[matching receipts](https://github.com/Archelunch/tapelint/blob/main/docs/audit.md).
Both library calls run offline.

## Run your own predictor

```python
import json
import tapelint as tl

config = dict(dataset=[{"id": "one", "input": {"count": 3}, "expected": {"count": 3}}],
              schema={"type": "object"})
report = tl.run(**config, predict=lambda task: json.dumps(task["input"]))
assert report["passed"]
```

Replace the example with a function that returns the original response string or a captured attempt. Use `arun` with async clients. Pass a Pydantic class as `schema` or use a JSON Schema. See [experiments](https://github.com/Archelunch/tapelint/blob/main/docs/experiments.md) for editable suites, direct providers and budget controls. Your own callbacks can incur charges.
