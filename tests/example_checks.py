"""Offline checks for the README comparison, four-field tasks and chat adapter."""

from pathlib import Path
import json
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "examples"))
from four_fields import tasks
from score_four_fields import score
from import_chat import record
from tapelint import capture, compare, load

payouts = Path(__file__).resolve().parents[1] / "docs/provider-audit/payouts"
baseline = load(payouts / "primeintellect.jsonl")
for route in ("inworld", "modal"):
    change = compare(
        baseline, load(payouts / f"{route}.jsonl"), varying="provider", checks=["target"]
    )
    assert change["schema"]["both_pass"] == 4
    assert change["target"]["loss"] == 2
    assert change["target"]["both_pass"] == change["target"]["both_fail"] == 1

plan = tasks()
assert (
    len(plan) == len({(r["case"]["id"], r["layout"], r["extra"]) for r in plan}) == 480
)
samples = [
    dict(
        raw=json.dumps(
            {k: r["case"]["expected"][k] for k in r["case"]["schema"]["properties"]}
        )
    )
    for r in plan
]
assert all(r["full"] and r["exact"] and r["consistent"] for r in score(plan, samples))
q = next(
    r
    for r in plan
    if r["case"]["id"] == "sum-0"
    and r["layout"] == "third"
    and r["extra"] == "dependent"
)


def examine(raw):
    return score([q], [dict(raw=raw)])[0]


wrong = examine('{"left":7,"right":3,"combined":11,"extra":11}')
assert (
    wrong["inputs"]
    and wrong["followed"]
    and not wrong["correct"]
    and not wrong["fourth"]
)
lucky = examine('{"left":8,"right":3,"combined":10,"extra":10}')
assert lucky["correct"] and not lucky["consistent"] and not lucky["inputs"]
reordered = examine('{"combined":10,"left":7,"right":3,"extra":10}')
assert reordered["full"] and not reordered["third"] and not reordered["exact"]
assert not examine('{"left":7,"right":3,"combined":11,"combined":10,"extra":10}')[
    "valid"
]
assert not examine('```json\n{"left":7,"right":3,"combined":10,"extra":10}\n```')[
    "valid"
]
with capture() as run:
    for i in range(2):
        raw = '{"left":7,"right":3,"combined":10,"extra":10}'
        record(
            run,
            dict(
                case=q["case"],
                index=i,
                http=200 if i else 429,
                headers={"secret": "private-header"},
                request={"messages": ["private-prompt"], "temperature": 0},
                response={"choices": [{"message": {"content": raw}}]} if i else {},
            ),
        )
    assert "private-" not in str(run.records)
    r = run.inspect()["cases"][0]
    assert r["first_delivery"] == "fail" and r["eventual"] == "pass"

with capture() as run:
    for i in range(2):
        record(
            run,
            dict(
                case=q["case"],
                index=i,
                http=200,
                request={
                    "max_completion_tokens": 64,
                    "reasoning_effort": "high",
                    "reasoning": {"max_tokens": 60},
                },
                response={
                    "choices": [
                        {
                            "message": {"content": "", "refusal": "no" if i else None},
                            "finish_reason": "length",
                        }
                    ],
                    "usage": {
                        "completion_tokens": 64,
                        "completion_tokens_details": {"reasoning_tokens": 64},
                        "cost": 0.001,
                    },
                },
            ),
        )
    result = run.inspect()
    assert (
        result["summary"]["exhausted"] == 1 and result["summary"]["missing_cost"] == 0
    )
    assert result["metadata"][0]["setting"] == "high"
    assert result["reports"][1]["diagnosis"]["symptom"] == "refused"

missing = examine('{"left":7,"right":3,"combined":10}')
assert (
    not missing["valid"]
    and missing["readable_consistent"]
    and missing["observed_third"]
)
try:
    score([q], [dict(raw="{}", request={"messages": [{"content": "other"}]})])
except ValueError:
    pass
else:
    raise AssertionError("mismatched prompt")

for message, state in [({}, "absent"), ({"content": None}, "null"), ({"content": ""}, "empty"), ({"content": "{"}, "partial")]:
    with capture() as sample:
        record(sample, {
            "case": {"id": "budget", "schema": True}, "http": 200,
            "request": {"max_tokens": 100},
            "response": {"choices": [{"message": message, "finish_reason": "length"}],
                         "usage": {"completion_tokens": 100, "reasoning_tokens": 100}},
        })
        diagnosis = sample.inspect()["reports"][0]["diagnosis"]
        assert diagnosis["content_state"] == state
        assert diagnosis["possible_exhaustion"] == (state in ("absent", "null"))

with capture() as sample:
    record(sample, {
        "case": {"id": "filtered", "schema": True}, "http": 200,
        "response": {"choices": [{"message": {}, "finish_reason": "content_filter"}]},
    })
    assert sample.inspect()["reports"][0]["diagnosis"]["symptom"] == "refused"
