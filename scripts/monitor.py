"""Run bounded native audits and publish validated counts, plan hashes and task flags."""

import argparse
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
CALLS = 8
PACK = "dependencies@1"
LIMIT = 5_000_000
MAX_CONDITIONS = 512
EFFORTS = {"default", "none", "minimal", "low", "medium", "high", "xhigh", "max"}
SIGNATURES = {"alphabetical", "preserved", "required_order", "mixed", "incomplete"}
METRICS = (
    "sent",
    "verified",
    "valid",
    "exact",
    "correct",
    "full",
    "copied_wrong",
    "exhausted",
    "possible_exhaustion",
    "cost_micros",
    "unpriced",
)
STATES = {
    "complete",
    "incomplete",
    "expired",
    "budget",
    "halted",
    "unpriced",
    "overrun",
    "stopped",
    "error",
}


def require(condition, message="invalid monitor configuration or snapshot"):
    if not condition:
        raise ValueError(message)


def positive(n):
    return type(n) is int and 0 < n <= LIMIT


def identity(route):
    model, tag, name = (route[k] for k in ("model", "provider", "expected_provider"))
    slug = r"[A-Za-z0-9][A-Za-z0-9._:-]*"
    for value in (model, tag, name):
        require(
            isinstance(value, str)
            and len(value) <= 128
            and "sk-or-" not in value.lower()
        )
    require(re.fullmatch(slug + "/" + slug, model))
    require(tag != "local" and re.fullmatch(slug + "(?:/" + slug + ")*", tag))
    require(
        re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9 ._&()+-]*", name) and name == name.strip()
    )
    return dict(model=model, provider=tag, expected_provider=name)


def date(value):
    today = dt.date.fromisoformat(value)
    require(value == today.isoformat())
    return today


def expand(config):
    require(set(config) == {"routes", "stop_micros", "price_until"})
    require(positive(config["stop_micros"]))
    date(config["price_until"])
    require(
        isinstance(config["routes"], list)
        and 0 < len(config["routes"]) <= MAX_CONDITIONS
    )
    seen = set()
    for r in config["routes"]:
        require(
            set(r)
            == {"model", "provider", "expected_provider", "reserve_micros", "efforts"}
        )
        require(
            positive(r["reserve_micros"])
            and isinstance(r["efforts"], list)
            and r["efforts"]
        )
        for effort in r["efforts"]:
            key = (r["model"], r["provider"], effort)
            require(
                effort in EFFORTS and key not in seen and len(seen) < MAX_CONDITIONS
            )
            seen.add(key)
            yield {
                **identity(r),
                "effort": effort,
                "reserve_micros": r["reserve_micros"],
            }


def reversed_week(day):
    # Monday-based, including years with 53 ISO weeks.
    return (day - dt.date(1970, 1, 5)).days // 7 % 2 == 1


def preview(config):
    rows = list(expand(config))
    day = dt.datetime.now(dt.timezone.utc).date()
    content = json.dumps(
        [PACK, day.isoformat(), config], sort_keys=True, separators=(",", ":")
    )
    return dict(
        pack=PACK,
        date=day.isoformat(),
        reverse=reversed_week(day),
        conditions=len(rows),
        calls=len(rows) * CALLS,
        reserve_micros=sum(r["reserve_micros"] * CALLS for r in rows),
        stop_micros=config["stop_micros"],
        price_until=config["price_until"],
        routes=rows,
        approval=hashlib.sha256(content.encode()).hexdigest(),
    )


def invoke(binary, args, key=None):
    env = {"PATH": os.environ.get("PATH", "")}
    if key:
        env["OPENROUTER_API_KEY"] = key
    p = subprocess.run(
        [binary, "audit", *args], env=env, capture_output=True, timeout=600
    )
    require(p.returncode == 0 and len(p.stdout) <= 4_194_304, "audit command failed")
    require(key is None or key.encode() not in p.stdout)
    return json.loads(p.stdout)


def audit_args(row, allowance, expires, reverse=False):
    args = [
        "--model",
        row["model"],
        "--provider",
        row["provider"],
        "--provider-name",
        row["expected_provider"],
        "--format",
        "json",
        "--reserve-micros",
        str(row["reserve_micros"]),
        "--stop-micros",
        str(allowance),
        "--price-expires",
        str(expires),
    ]
    if row["effort"] != "default":
        args += ["--effort", row["effort"]]
    if reverse:
        args.append("--reverse")
    return args


def check_metrics(data):
    require(data["signature"] in SIGNATURES)
    for field in METRICS:
        n = data[field]
        require(
            type(n) is int and 0 <= n <= (10**12 if field == "cost_micros" else CALLS)
        )
    require(
        data["full"]
        <= data["correct"]
        <= data["valid"]
        <= data["verified"]
        <= data["sent"]
    )
    require(data["exact"] <= data["valid"] and data["unpriced"] <= data["sent"])
    require(data["copied_wrong"] <= data["valid"] - data["correct"])
    require(
        data["exhausted"] + data["possible_exhaustion"]
        <= data["verified"] - data["valid"]
    )
    require((data["signature"] == "incomplete") == (data["valid"] < CALLS))
    require((data["signature"] == "preserved") == (data["exact"] == CALLS))


def route_args(row):
    args = [
        "--model",
        row["model"],
        "--provider",
        row["provider"],
        "--provider-name",
        row["expected_provider"],
        "--format",
        "json",
    ]
    if row["effort"] != "default":
        args.extend(["--effort", row["effort"]])
    return args


TASKS = (
    "third",
    "last",
    "alphabetical",
    "required",
    "last-repeat",
    "third-repeat",
    "counter-third",
    "counter-first",
)
FLAGS = tuple(name for name in METRICS if name != "cost_micros")


def stable_plan(preview, row, reverse):
    plan = {
        k: preview[k]
        for k in (
            "version",
            "pack",
            "model",
            "provider",
            "provider_name",
            "effort",
            "reverse",
            "tasks",
        )
    }
    require(
        plan["version"] == 1 and plan["pack"] == PACK and plan["reverse"] is reverse
    )
    require(
        plan["model"] == row["model"]
        and plan["provider"] == row["provider"]
        and plan["provider_name"] == row["expected_provider"]
        and plan["effort"] == row["effort"]
    )
    require(
        tuple(t["id"] for t in plan["tasks"]) == (TASKS[::-1] if reverse else TASKS)
    )
    return plan


def validate_evidence(row, reverse):
    require(
        isinstance(row["plan_sha256"], str)
        and re.fullmatch("[0-9a-f]{64}", row["plan_sha256"])
    )
    flags = row["task_flags"]
    require(isinstance(flags, list) and len(flags) == CALLS)
    for n, bits in enumerate(flags[::-1] if reverse else flags):
        require(type(bits) is int and 0 <= bits < 1 << len(FLAGS))
        (
            sent,
            verified,
            valid,
            exact,
            correct,
            full,
            copied,
            likely,
            possible,
            unpriced,
        ) = [(bits >> i) & 1 for i in range(len(FLAGS))]
        require(
            sent == (n < row["sent"]) and full <= correct <= valid <= verified <= sent
        )
        require(
            exact <= valid
            and copied <= valid - correct
            and likely + possible <= verified - valid
            and unpriced <= sent
        )
    for i, name in enumerate(FLAGS):
        require(sum((bits >> i) & 1 for bits in flags) == row[name])


def evidence(preview, data, row, reverse):
    # Legacy aggregate-only snapshots can still be read. Never copy free text from a response.
    if "tasks" not in preview and "items" not in data:
        return {}
    plan = stable_plan(preview, row, reverse)
    items = data["items"]
    require(tuple(t["id"] for t in items) == TASKS)
    flags = []
    for i, t in enumerate(items):
        if t["sent"]:
            require(t["position"] == (CALLS - i if reverse else i + 1))
        require(all(type(t.get(k, False)) is bool for k in FLAGS))
        flags.append(sum(1 << j for j, k in enumerate(FLAGS) if t.get(k)))
    out = dict(plan_sha256=sha(compact(plan) + "\n"), task_flags=flags)
    validate_evidence({**data, **out}, reverse)
    return out


def verify_plan(binary, selection, output, root=ROOT / "docs"):
    stamp, _, index = selection.partition("/")
    entries = history((root / "observatory/index.html").read_text(encoding="utf-8"))
    week = next((w for w in entries if w["date"] == stamp), None)
    require(
        week and 1 <= int(index) <= len(week["routes"]), "unknown snapshot or route"
    )
    row = week["routes"][int(index) - 1]
    require("plan_sha256" in row, "aggregate only")
    args = route_args(row) + (["--reverse"] if week["reverse"] else [])
    plan = stable_plan(invoke(binary, args), row, week["reverse"])
    text = compact(plan) + "\n"
    require(sha(text) == row["plan_sha256"], "plan digest mismatch")
    if output:
        with output.open("xb") as f:
            f.write(text.encode())
    print("Request plan matched. Private replies were not replayed.")


def measure(config, binary, key, call=invoke):
    plan = preview(config)
    require(key and key not in json.dumps(plan), "missing or invalid monitoring key")
    expires = int(
        dt.datetime.combine(
            date(plan["price_until"]), dt.time.max, dt.timezone.utc
        ).timestamp()
    )
    report = dict(
        pack=PACK,
        date=plan["date"],
        reverse=plan["reverse"],
        routes=[],
    )
    left = plan["stop_micros"]
    halted = False
    for row in plan["routes"]:
        item = {
            **identity(row),
            "effort": row["effort"],
            "signature": "incomplete",
            **dict.fromkeys(METRICS, 0),
        }
        report["routes"].append(item)
        batch = row["reserve_micros"] * CALLS
        if halted:
            item["state"] = "halted"
        elif expires <= time.time():
            item["state"] = "expired"
        elif batch > left:
            item["state"] = "budget"
        else:
            args = audit_args(row, batch, expires, report["reverse"])
            try:
                preview_result = call(binary, args, None)
                require(
                    preview_result["calls"] == CALLS
                    and preview_result["pack"] == PACK
                    and preview_result["approval"]
                )
                data = call(
                    binary, [*args, "--approve", preview_result["approval"]], key
                )
                require(data["planned"] == CALLS and data["pack"] == PACK)
                check_metrics(data)
                stopped = data["stopped"]
                require(stopped is not None or data["sent"] == CALLS)
                item.update(evidence(preview_result, data, row, report["reverse"]))
                item.update({k: data[k] for k in (*METRICS, "signature")})
                left -= data["cost_micros"]
                if data["unpriced"]:
                    state = "unpriced"
                elif data["cost_micros"] > batch or stopped == "over_reserve":
                    state = "overrun"
                elif stopped is not None:
                    state = "stopped"
                elif data["signature"] == "incomplete":
                    state = "incomplete"
                else:
                    state = "complete"
            except (
                OSError,
                ValueError,
                TypeError,
                KeyError,
                subprocess.SubprocessError,
            ):
                # A lost subprocess may already have sent requests. Never retry.
                state = "error"
            item["state"] = state
            halted = state not in ("complete", "incomplete")
    return report


START = '<script id="history" type="application/json">'
END = "</script>"
DOCS = ROOT / "docs"


def validate(snapshot):
    require(
        set(snapshot) == {"pack", "date", "reverse", "routes"}
        and snapshot["pack"] == PACK
    )
    require(snapshot["reverse"] is reversed_week(date(snapshot["date"])))
    rows = snapshot["routes"]
    require(isinstance(rows, list) and 0 < len(rows) <= MAX_CONDITIONS)
    seen = set()
    for r in rows:
        fields = {*identity(r), "effort", "state", "signature", *METRICS}
        if "plan_sha256" in r:
            fields.update(("plan_sha256", "task_flags"))
        require(set(r) == fields)
        require(r["state"] in STATES and r["effort"] in EFFORTS)
        key = (r["model"], r["provider"], r["effort"])
        require(key not in seen)
        seen.add(key)
        check_metrics(r)
        if "plan_sha256" in r:
            validate_evidence(r, snapshot["reverse"])
        if r["state"] in {"budget", "expired", "error", "halted"}:
            require(not any(r[m] for m in METRICS))
        require((r["state"] == "unpriced") == bool(r["unpriced"]))
        if r["state"] in {"complete", "incomplete"}:
            require(
                r["sent"] == CALLS
                and (r["state"] == "complete") == (r["valid"] == CALLS)
            )


def history(text):
    require(text.count(START) == 1)
    payload, marker, _ = text.split(START)[1].partition(END)
    require(marker)
    entries = json.loads(payload)
    require(isinstance(entries, list) and len(entries) <= 52)
    for i, entry in enumerate(entries):
        validate(entry)
        new_week(entries[:i], date(entry["date"]))
    return entries


def new_week(entries, day):
    if entries:
        previous = date(entries[-1]["date"])
        require(
            day > previous and day.isocalendar()[:2] != previous.isocalendar()[:2],
            "a snapshot already exists for this ISO week or later",
        )


def publish(snapshot, root=DOCS, config=None):
    validate(snapshot)
    if config is not None:
        approved = list(expand(config))
        require(len(approved) == len(snapshot["routes"]))
        for row, approved_row in zip(snapshot["routes"], approved):
            require(
                identity(row) == identity(approved_row)
                and row["effort"] == approved_row["effort"]
            )
    page = root / "observatory/index.html"
    md = root / "PROVIDER_SCORECARD.md"
    require(not any(f.is_symlink() for f in (root, page.parent, page, md)))
    document = page.read_text(encoding="utf-8")
    entries = history(document)
    day = date(snapshot["date"])
    require(day <= dt.datetime.now(dt.timezone.utc).date())
    new_week(entries, day)
    rows = snapshot["routes"]
    entries.append(snapshot)
    payload = json.dumps(
        entries[-52:], separators=(",", ":"), ensure_ascii=True
    ).replace("<", "\\u003c")
    prefix, body = document.split(START)
    summary = [
        "# Provider scorecard",
        "",
        f"Measured {day} UTC with `{PACK}` in {'reverse' if snapshot['reverse'] else 'forward'} order. Each condition has {CALLS} planned calls. See the [interactive observatory](observatory/index.html) and [method](scorecard.md).",
        "",
        "| Model | Tag | Expected provider | Effort | Status | Valid | Order | All fields correct |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for r in rows:
        counts = f"{r['full']}/{r['valid']}" if r["valid"] else "—"
        summary.append(
            f"| {r['model']} | {r['provider']} | {r['expected_provider']} | {r['effort']} | {r['state']} | {r['valid']}/{CALLS} | {r['signature']} | {counts} |"
        )
    page.write_text(
        prefix + START + payload + END + body.split(END, 1)[1], encoding="utf-8"
    )
    md.write_text("\n".join(summary) + "\n", encoding="utf-8")


DEMO = '<script id="synthetic" type="application/json">'
RECIPE = "synthetic-routes@1"


def compact(value):
    # Preserve object order. It is an experimental control.
    return json.dumps(value, ensure_ascii=True, separators=(",", ":"), allow_nan=False)


def sha(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def simulate(task, plan, pattern, index, mistakes):
    """Generate fictional replies. No production log is accepted as an input."""
    fields = task["fields"]
    ordered = list(task["schema"]["properties"])
    if pattern == "A" or (pattern == "M" and index % 2):
        ordered.sort()
    elif pattern == "R":
        ordered = task["schema"]["required"]
    values = dict(task["expected"])
    if index < mistakes:
        x, y, total, copy = fields
        values[x] += 1
        values[total] = values[copy] = values[x] - values[y]
    request = task["request"]
    attempt = dict(
        requested=plan["provider"],
        reported_model=plan["model"],
        provider=plan["provider_name"],
        http=200,
        finish="stop",
        cost=0,
        request=request,
        raw=compact({k: values[k] for k in ordered}),
    )
    if pattern == "?" and index >= 6:
        limit = request["max_tokens"]
        attempt.update(
            finish="length",
            output_tokens=limit,
            reasoning_tokens=limit,
            raw="" if index == 6 else None,
        )
    return dict(
        version=1,
        case={k: task[k] for k in ("id", "schema", "expected")},
        attempt=attempt,
    )


def synthetic_route(binary, folder, prefix, row, reverse, pattern, mistakes):
    """Replay an ordered synthetic record for every assignment using the native evaluator."""
    args = route_args(row)
    preview = invoke(binary, args + (["--reverse"] if reverse else []))
    require(preview["pack"] == PACK and preview["calls"] == CALLS)
    plan = stable_plan(preview, row, reverse)
    records = [
        simulate(t, plan, pattern, i, mistakes) for i, t in enumerate(plan["tasks"])
    ]
    payload = "".join(compact(r) + "\n" for r in records)
    path = folder / (prefix + ".jsonl")
    path.write_bytes(payload.encode())
    scored = invoke(binary, [*args, "--records", str(path)])
    check_metrics(scored)
    require(
        scored["pack"] == PACK
        and scored["sent"] == CALLS
        and scored["cost_micros"] == 0
    )
    require(len(scored["items"]) == CALLS and scored["stopped"] is None)
    manifest = {}
    for kind, data in (("plan", plan), ("score", scored)):
        text = compact(data) + "\n"
        (folder / f"{prefix}.{kind}.json").write_bytes(text.encode())
        manifest[kind] = sha(text)
    manifest["records"] = sha(payload)
    tasks = []
    for position, (item, record) in enumerate(
        zip(sorted(scored["items"], key=lambda t: t["position"]), records), 1
    ):
        require(item["id"] == record["case"]["id"] and item["position"] == position)
        observed = json.loads(record["attempt"]["raw"] or "null")
        tasks.append(
            {
                "id": item["id"],
                "position": position,
                "expected": record["case"]["expected"],
                "observed": observed,
                "valid": item["valid"],
                "full": item.get("full"),
                "copied_wrong": item.get("copied_wrong"),
                "exact": item.get("exact"),
                "symptom": item["diagnosis"]["symptom"],
            }
        )
    return {
        **row,
        **{k: scored[k] for k in (*METRICS, "signature")},
        "state": "complete" if scored["valid"] == CALLS else "incomplete",
        "files": prefix,
        "sha256": manifest,
        "tasks": tasks,
    }


def build_examples(binary, recipe_path, folder):
    raw = recipe_path.read_bytes()
    recipe = json.loads(raw)
    require(recipe["version"] == RECIPE and recipe["pack"] == PACK)
    require(len(recipe["dates"]) == 6 and len(recipe["conditions"]) == 7)
    weeks = []
    for i, stamp in enumerate(recipe["dates"]):
        reverse = reversed_week(date(stamp))
        new_week(weeks, date(stamp))
        routes = []
        for j, (model, provider, effort, patterns, errors) in enumerate(
            recipe["conditions"]
        ):
            require(
                len(patterns) == len(errors) == 6
                and patterns[i] in "PARM?-"
                and effort in EFFORTS
            )
            if patterns[i] == "-":
                continue
            require(errors[i] in "0123456")
            row = identity(
                dict(
                    model="example/" + model,
                    provider=provider,
                    expected_provider="Example " + provider.split("/")[0].title(),
                )
            )
            row["effort"] = effort
            routes.append(
                synthetic_route(
                    binary,
                    folder,
                    f"{stamp}-{j + 1}",
                    row,
                    reverse,
                    patterns[i],
                    int(errors[i]),
                )
            )
        weeks.append(dict(date=stamp, reverse=reverse, routes=routes))
    return dict(
        synthetic=True,
        version=RECIPE,
        pack=PACK,
        recipe_sha256=hashlib.sha256(raw).hexdigest(),
        weeks=weeks,
    )


def reproduce(binary, rebuild=False, output=None, root=DOCS):
    import tempfile

    page = root / "observatory/index.html"
    recipe = page.with_name("recipe.json")
    require(not any(p.is_symlink() for p in (page.parent, page, recipe)))
    text = page.read_text(encoding="utf-8")
    require(text.count(DEMO) == 1)
    prefix, body = text.split(DEMO)
    old, marker, suffix = body.partition(END)
    require(marker)
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        if output is not None:
            output.mkdir(mode=0o700)
            folder = output
        demo = build_examples(binary, recipe, folder)
        payload = compact(demo).replace("<", "\\u003c")
        if rebuild:
            page.write_text(prefix + DEMO + payload + END + suffix, encoding="utf-8")
        else:
            require(payload == old, "synthetic evidence differs from the native replay")
        if output is not None:
            (folder / "manifest.json").write_bytes((payload + "\n").encode())
    n = sum(len(w["routes"]) for w in demo["weeks"])
    print(
        f"{n} synthetic conditions, {n * CALLS} offline task checks. No live measurements."
    )
    return demo


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--config",
        type=Path,
        help="Public route configuration. Defaults to TAPELINT_MONITOR.",
    )
    parser.add_argument("--bin", default="tapelint")
    parser.add_argument("--output", type=Path)
    actions = parser.add_mutually_exclusive_group()
    actions.add_argument(
        "--publish",
        type=Path,
        help="Merge a validated snapshot into the local checkout",
    )
    actions.add_argument("--approve", help="Approve one paid run using the plan digest")
    actions.add_argument(
        "--scheduled",
        action="store_true",
        help="Run a pre-approved schedule in GitHub Actions",
    )
    actions.add_argument(
        "--verify-demo",
        action="store_true",
        help="Replay the synthetic observatory offline. Use --output to export to a fresh directory.",
    )
    actions.add_argument(
        "--rebuild-demo",
        action="store_true",
        help="Regenerate only the local synthetic example layer from recipe.json.",
    )
    actions.add_argument(
        "--verify-plan",
        metavar="DATE/N",
        help="Regenerate one measured request plan offline and check its digest",
    )
    args = parser.parse_args()
    if args.verify_plan:
        try:
            verify_plan(args.bin, args.verify_plan, args.output)
        except (
            OSError,
            TypeError,
            ValueError,
            KeyError,
            subprocess.SubprocessError,
        ) as exc:
            sys.exit(f"Offline plan check failed ({exc})")
        return
    if args.verify_demo or args.rebuild_demo:
        if args.config:
            parser.error("the offline demo uses the built-in recipe only")
        try:
            reproduce(args.bin, args.rebuild_demo, args.output)
        except (
            OSError,
            ValueError,
            TypeError,
            KeyError,
            subprocess.SubprocessError,
        ) as exc:
            sys.exit(f"Offline observatory check failed ({exc})")
        return
    if args.publish:
        config = None
        if os.environ.get("GITHUB_ACTIONS") == "true":
            config = json.loads(os.environ.get("TAPELINT_MONITOR", "{}"))
            require(isinstance(config, dict))
        publish(json.loads(args.publish.read_text(encoding="utf-8")), config=config)
        return
    config = json.loads(
        args.config.read_text(encoding="utf-8")
        if args.config
        else os.environ.get("TAPELINT_MONITOR", "{}")
    )
    plan = preview(config)
    if args.approve is None and not args.scheduled:
        print(json.dumps(plan, indent=2))
        return
    if args.scheduled:
        require(
            os.environ.get("GITHUB_ACTIONS") == "true"
            and os.environ.get("ENABLE_MONITOR") == "true"
            and os.environ.get("GITHUB_REF") == "refs/heads/main",
            "schedule is not enabled on main",
        )
        entries = history((DOCS / "observatory/index.html").read_text())
        new_week(entries, dt.datetime.now(dt.timezone.utc).date())
    else:
        require(
            args.approve == plan["approval"],
            "configuration changed, review a fresh preview",
        )
    require(args.output is not None, "choose a fresh output path")
    with args.output.open("x", encoding="utf-8") as f:
        snapshot = measure(config, args.bin, os.environ.get("OPENROUTER_API_KEY"))
        validate(snapshot)
        json.dump(snapshot, f, indent=2)
    rows = snapshot["routes"]
    print(
        f"{sum(r['state'] == 'complete' for r in rows)} of {len(rows)} complete. Reported cost in USD millionths {sum(r['cost_micros'] for r in rows)}."
    )
    if any(r["state"] != "complete" for r in rows):
        print("Coverage gap. Review the snapshot before relying on these observations.")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, TypeError, KeyError, OSError):
        sys.exit(
            "Check the monitor configuration, approval, UTC week, budget, key and output path. No retry performed."
        )
