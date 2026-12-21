"""Exercise a locally installed wheel or npm package on synthetic saved replies."""

import json
from pathlib import Path
import subprocess


def verify(evaluate, replay, compare):
    examples = Path(__file__).resolve().parents[1] / "examples" / "replay"
    before, after = [(examples / f"{name}.jsonl").read_text() for name in ("before", "after")]
    study = replay(after)
    report = evaluate(after)
    assert report == study["reports"][0]
    assert report["diff"] == ["/steps/0/delta"]
    diff = compare(before, after)
    assert diff["target"]["both_pass"] == 1 and diff["full"]["loss"] == 1
    for command, paths, expected in (
        ("replay", ["after"], study),
        ("compare", ["before", "after"], diff),
    ):
        result = subprocess.check_output([
            "tapelint", command, *[examples / f"{p}.jsonl" for p in paths], "--format", "json"
        ])
        assert json.loads(result) == expected


if __name__ == "__main__":
    from tapelint import compare, evaluate, replay

    verify(evaluate, replay, compare)
    from tapelint import audit, demo

    assert demo() == json.loads(subprocess.check_output(["tapelint", "audit", "--demo", "--format", "json"]))
    assert demo()["copied_wrong"] == 1
    assert audit(model="example/model", provider="mock")["calls"] == 8

    import tapelint as tl
    receipts = Path(__file__).resolve().parents[1] / "examples/suites/invoices.jsonl"
    result = tl.run(**tl.suite("invoices"), records=receipts)
    assert [r["passed"] for r in result["summary"]] == [3, 4, 3]
    assert result == json.loads(subprocess.check_output(
        ["tapelint", "eval", "--suite", "invoices", "--records", receipts, "--format", "json"]))
    cfg = tl.suite("invoices")
    assert tl.validate_grader(**tl.suite("ledger"))["passed"]
    assert tl.inspect(tl.to_study(receipts, config=cfg), config=cfg) == result
    assert result["summary"][0]["acceptance"]["passed"] == 4
    assert result["summary"][0]["correctness"]["passed"] == 3
    assert callable(tl.instrument)
