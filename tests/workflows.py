"""Public API contract for both a checkout and an installed wheel."""

import asyncio
import json
from pathlib import Path
import tempfile
import tapelint as t

schema = {
    "type": "object",
    "properties": {"total": {"type": "integer"}, "delta": {"type": "integer"}},
    "required": ["total"],
}
expected = {"total": 5, "delta": 0}
ok = '{"total":5,"delta":0}'
case = t.Case(id="tx", schema=schema, expected=expected, targets=["/total"])
before = [case.attempt(raw='{"total":5,"delta":-7}'), case.attempt(raw=ok, index=1)]
after = [case.attempt(raw='{"total":3,"delta":-7}'), case.attempt(raw=ok, index=1)]
assert t.evaluate(response=ok, schema=schema, expected=expected)["full"] == "pass"
assert t.evaluate(response='{"total":3,"total":5}', schema=schema)["parse"] == "fail"
assert t.evaluate(response="null", schema=True, expected=None)["full"] == "pass"
assert t.evaluate(before[0])["target"] == "pass"
assert t.replay(iter(after))["cases"][0]["first_target"] == "fail"
diff = t.compare(before, after)
assert not diff["passed"] and diff["first_target"]["loss"] == 1
assert diff.regressions()[0]["id"] == "tx"
assert t.compare(before, after, checks=["full", "target"])["passed"]
assert (
    t.compare(
        [case.attempt(raw=ok, provider="one")],
        [case.attempt(raw=ok, provider="two")],
        varying="provider",
    )["matched"]
    == 1
)
assert (
    t.compare(
        [case.attempt(raw=ok, request={"seed": 1})],
        [case.attempt(raw=ok, request={"seed": 2})],
    )["excluded"]
    == 1
)
with tempfile.TemporaryDirectory() as d:
    path = Path(d) / "run.jsonl"
    with t.capture() as run:
        run.record(case, raw=ok, application={"total": 3, "delta": 0})
    assert run.inspect()["reports"][0]["application_target"] == "fail"
    run.save(path)
    assert t.replay(t.load(path)) == run.inspect()
    diff.export(Path(d) / "report.html")
    assert "first_target" in (Path(d) / "report.html").read_text()
    try:
        run.save(path)
    except FileExistsError:
        pass
    else:
        raise AssertionError("overwrote captured replies")

for metadata in (
    {"headers": {"Authorization": "fixture"}},
    {"request": {"headers": {"Authorization": "fixture"}}},
):
    with tempfile.TemporaryDirectory() as folder:
        dest = Path(folder) / "invalid.jsonl"
        run = t.capture()
        run.record(case, raw=ok, **metadata)
        try:
            run.save(dest)
        except ValueError:
            pass
        assert not dest.exists()

assert t.demo()["copied_wrong"] == 1
route = {"model": "example/model", "provider": "mock", "provider_name": "Mock"}
task = t.audit(**route)["tasks"][0]
control = t.Case(id=task["id"], schema=task["schema"], expected=task["expected"])
row = control.attempt(
    raw=None, content_state="null", finish="length", http=200,
    output_tokens=768, reasoning_tokens=768, provider="Mock", requested="mock",
    request=task["request"], reported_model="example/model",
)
receipt = t.audit(**route, records=[row])
assert receipt["signature"] == "incomplete"
assert receipt["possible_exhaustion"] == 1 and receipt["exhausted"] == 0
assert t.evaluate(row)["diagnosis"]["content_state"] == "null"


cfg = dict(dataset=[{"id": "one", "input": "bill", "expected": expected}],
           prompt="Compute {input}", schema=schema, variants=["original", "reverse"])
assert t.plan(**cfg)["calls"] == 2
assert t.plan(**t.suite("invoices"))["calls"] == 12


def predict(task):
    assert task["prompt"] == "Compute bill" and "expected" not in task
    return t.capture_response("anthropic", {
        "content": [{"type": "thinking"}, {"type": "text", "text": ok}],
        "stop_reason": "end_turn",
    }, application=expected)


async def predict_async(task):
    return predict(task)


result = t.run(**cfg, predict=predict, keep_records=True,
               scorers={"fee": lambda task, a: json.loads(a["raw"])["delta"] == 0})
assert result["passed"] and result["rows"][0]["checks"]["fee"]
assert result["rows"][0]["report"]["application"] == "pass"
saved = "\n".join(map(json.dumps, reversed(result["records"])))
assert t.run(**cfg, records=saved) == asyncio.run(t.arun(**cfg, predict=predict_async))
assert not t.run(**cfg, records=result["records"][:1])["passed"]
local = dict(kind="local", model="test", base_url="http://127.0.0.1:8000/v1")
assert t.detect(local)["calls"] == 2
assert t.plan(**cfg, provider=local)["approval"]
try:
    t.run(**cfg, provider=local)
except ValueError:
    pass
else:
    raise AssertionError("execution without approval")

isolated = dict(dataset=[{"id": "snap", "input": 1, "expected": 1}], schema=True)


def mutate_reference(task):
    isolated["dataset"][0]["expected"] = 9
    return "9"


def mutate_reply(task, attempt):
    attempt["raw"] = "1"
    return True


snap = t.run(**isolated, predict=mutate_reference, keep_records=True,
             scorers={"mutator": mutate_reply, "original": lambda _, a: a["raw"] == "9"})
assert not snap["passed"] and snap["records"][0]["attempt"]["raw"] == "9"
assert snap["rows"][0]["checks"]["original"] and snap["custom_checks"] == ["mutator", "original"]
assert t.compare_runs(saved, saved, **cfg)["passed"]
assert not t.compare_runs(saved, [], **cfg)["passed"]
try:
    t.capture_response("openai", {"choices": [{"message": {"content": ok}, "finish_reason": "stop"}]},
                       request={"Headers": {"Authorization": "example"}})
except ValueError as exc:
    assert "credentials" in str(exc)
else:
    raise AssertionError("captured headers")

for name in ("stock", "ledger", "support", "inventory", "invoices"):
    design = t.suite(name)
    verdict = t.validate_grader(**design)
    assert verdict["passed"] and verdict["negative"] > 0
    examples = {r["id"]: r["expected"] for r in design["dataset"]}
    control_run = t.run(**design, predict=lambda task: json.dumps(examples[task["id"]]), keep_records=True)
    frozen = t.to_study(control_run.pop("records"), config=design)
    assert t.inspect(frozen, config=design) == control_run
    assert t.compare(frozen, frozen, config=design)["passed"]
    assert control_run["rows"][0]["correct"] is True
    assert control_run["rows"][0]["accepted"] is True
    bad = t.run(**design, predict=lambda task: json.dumps(design["controls"][0]["output"]), keep_records=True)
    regression = t.compare(frozen, bad["records"], config=design)
    assert not regression["passed"] and regression.regressions()
    assert regression.regressions()[0]["correctness_loss"]["stage"] == "values"
    design["checks"] = ["schema"]
    assert not t.validate_grader(**design)["passed"]
