"""Score a complete set of replies from four_fields.py without repairing JSON."""

from collections import Counter
import json
from pathlib import Path
import sys

import tapelint
from four_fields import LAYOUTS, TASKS, tasks


def score(plan, attempts):
    if len(attempts) != len(plan):
        raise ValueError("include one attempt per task, including transport failures")
    output = []
    for task, attempt in zip(plan, attempts):
        case = task["case"]
        messages = (attempt.get("request") or {}).get("messages")
        if messages and messages[-1].get("content") != task["prompt"]:
            raise ValueError(
                f"wrong prompt for {case['id']} {task['layout']} {task['extra']}"
            )
        record = dict(version=1, case=case, attempt=attempt)
        report = tapelint.evaluate(record)
        valid = all(report[k] == "pass" for k in ("delivery", "parse", "schema"))
        row = dict(
            id=case["id"],
            task=task["task"],
            layout=task["layout"],
            extra=task["extra"],
            valid=valid,
            readable=False,
            readable_consistent=False,
            observed_third=False,
            parsed=report["parse"] == "pass",
            delivered=report["delivery"] == "pass",
            correct=False,
            consistent=False,
            inputs=False,
            fourth=False,
            exact=False,
            third=False,
            full=False,
            followed=False,
        )
        expected = case["expected"]
        reply = json.loads(attempt["raw"]) if row["parsed"] else None
        if isinstance(reply, dict):
            keys = list(reply)
            row["observed_third"] = len(keys) >= 3 and keys[2] == "combined"
            row["readable"] = all(
                type(reply.get(key)) is type(expected[key])
                or (
                    type(expected[key]) is int
                    and type(reply.get(key)) is float
                    and reply[key].is_integer()
                )
                for key in ("left", "right", "combined")
            )
        if row["readable"]:
            a, b = int(reply["left"]), int(reply["right"])
            _, combine = TASKS[task["task"]]
            row["readable_consistent"] = reply["combined"] == combine(a, b)
        if valid:
            extra = (
                reply["combined"] if task["extra"] == "dependent" else expected["extra"]
            )
            row.update(
                correct=reply["combined"] == expected["combined"],
                consistent=row["readable_consistent"],
                inputs=(a, b) == (expected["left"], expected["right"]),
                fourth=reply["extra"] == expected["extra"],
                followed=reply["extra"] == extra,
                full=reply == expected,
                exact=list(reply) == list(case["schema"]["properties"]),
                third=list(reply)[2] == "combined",
            )
        assert row["correct"] == (valid and report["target"] == "pass")
        assert row["full"] == (valid and report["full"] == "pass")
        output.append(row)
    return output


def counts(rows):
    result = Counter(attempts=len(rows))
    for r in rows:
        result.update(k for k, v in r.items() if v is True)
    return dict(result)


def summary(rows):
    groups = {
        layout: {(r["id"], r["extra"]): r for r in rows if r["layout"] == layout}
        for layout in LAYOUTS
    }
    third = groups["third"]
    result = {}
    for layout, group in groups.items():
        if group.keys() != third.keys():
            raise ValueError("unpaired layout")
        result[layout] = counts(list(group.values()))
        if layout != "third":
            result[layout]["gains_moving_to_third"] = sum(
                third[k]["correct"] and not r["correct"] for k, r in group.items()
            )
            result[layout]["losses_moving_to_third"] = sum(
                r["correct"] and not third[k]["correct"] for k, r in group.items()
            )
    for key in ("extra", "task"):
        for value in sorted({r[key] for r in third.values()}):
            result["third_" + value] = counts(
                [r for r in third.values() if r[key] == value]
            )
    return result


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Supply JSONL envelopes with task_id and attempt.")
    plan = tasks()
    data = {}
    for line in Path(sys.argv[1]).read_text().splitlines():
        item = json.loads(line)
        key = item["task_id"]
        if key in data:
            sys.exit("duplicate task_id")
        data[key] = item["attempt"]
    keys = [f"{r['case']['id']}/{r['layout']}/{r['extra']}" for r in plan]
    if set(keys) != data.keys():
        sys.exit("missing or unexpected task_id")
    print(json.dumps(summary(score(plan, [data[k] for k in keys])), indent=2))
