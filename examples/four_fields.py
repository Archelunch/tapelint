"""Generate paired four-field tasks as JSONL. No model calls."""
import json
import random

FIELDS = ("left", "right", "combined", "extra")
LAYOUTS = {
    "third": FIELDS,
    "first": ("combined", "left", "right", "extra"),
    "second": ("left", "combined", "right", "extra"),
    "last": ("left", "right", "extra", "combined"),
    "swapped": ("right", "left", "combined", "extra"),
}
TASKS = {
    "sum": ("add left and right", lambda a, b: a + b),
    "difference": ("subtract right from left", lambda a, b: a - b),
    "product": ("multiply left by right", lambda a, b: a * b),
    "join": ("join left then right as text with a hyphen between", lambda a, b: f"{a}-{b}"),
}


def tasks():
    rows = []
    for task, (rule, combine) in TASKS.items():
        for i, (a, b) in enumerate([(7, 3), (9, 3), (14, 6), (14, 8), (38, 17), (42, 17), (12, 15), (12, 19)]):
            value = combine(a, b)
            for extra, instruction, answer in [
                ("constant", "write the integer 0", 0),
                ("distractor", "copy the unrelated reference number 73", 73),
                ("dependent", "write the combined value again", value),
            ]:
                expected = dict(left=a, right=b, combined=value, extra=answer)
                for layout, order in LAYOUTS.items():
                    keys = ", ".join(order)
                    prompt = (
                        f"Return one JSON object with exactly these keys in this order: {keys}. "
                        f"For left copy the integer {a}. For right copy the integer {b}. "
                        f"For combined, {rule}. For extra, {instruction}. No commentary."
                    )
                    properties = {k: {"type": "string" if isinstance(expected[k], str) else "integer"} for k in order}
                    schema = dict(type="object", properties=properties, required=list(FIELDS), additionalProperties=False)
                    case = dict(id=f"{task}-{i}", schema=schema, expected=expected, targets=["/combined"])
                    rows.append(dict(version=1, task=task, layout=layout, extra=extra, case=case, prompt=prompt))
    random.Random(734).shuffle(rows)
    return rows


if __name__ == "__main__":
    for item in tasks():
        print(json.dumps(item))
