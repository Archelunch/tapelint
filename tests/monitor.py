"""Offline weekly monitor checks. Live OpenRouter calls are never allowed here."""

import argparse
from pathlib import Path
from unittest import TestCase, main
from unittest.mock import patch
import importlib.util
import json
import tempfile

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("watch", ROOT / "scripts/monitor.py")
monitor = importlib.util.module_from_spec(spec)
spec.loader.exec_module(monitor)


def fixture(count=1):
    routes = [
        dict(
            model=f"example/model-{i}",
            provider="example/fp8",
            expected_provider="Example",
            efforts=["default", "low"],
            reserve_micros=100,
        )
        for i in range(count)
    ]
    return dict(stop_micros=100000, price_until="2099-01-01", routes=routes)


BIN = None


class Monitor(TestCase):
    def test_synthetic_task_evidence_checksums(self):
        page = monitor.DOCS / "observatory/index.html"
        text = page.read_text(encoding="utf-8")
        payload = text.split(monitor.DEMO)[1].split(monitor.END)[0]
        synthetic = json.loads(payload)
        self.assertIs(synthetic["synthetic"], True)
        self.assertEqual(synthetic["version"], monitor.RECIPE)
        self.assertEqual(synthetic["pack"], monitor.PACK)
        self.assertEqual(
            synthetic["recipe_sha256"],
            monitor.hashlib.sha256(
                page.with_name("recipe.json").read_bytes()
            ).hexdigest(),
        )
        conditions = 0
        for week in synthetic["weeks"]:
            self.assertEqual(
                week["reverse"], monitor.reversed_week(monitor.date(week["date"]))
            )
            for row in week["routes"]:
                conditions += 1
                monitor.check_metrics(row)
                self.assertTrue(row["model"].startswith("example/"))
                self.assertEqual(
                    [t["position"] for t in row["tasks"]], list(range(1, 9))
                )
                for metric in ("full", "valid", "exact", "copied_wrong"):
                    self.assertEqual(
                        row[metric], sum(t[metric] is True for t in row["tasks"])
                    )
                for digest in row["sha256"].values():
                    self.assertRegex(digest, r"^[0-9a-f]{64}$")
        self.assertEqual(conditions, 38)
        self.assertNotIn('"request":', payload)
        self.assertNotIn('"raw":', payload)
        with self.assertRaises(ValueError):
            monitor.validate(synthetic["weeks"][0])

    def test_reproduce_every_demo_cell_offline(self):
        if not BIN:
            self.skipTest("pass --bin for CLI integration")
        invoke = monitor.invoke

        def offline(binary, args, key=None):
            self.assertIsNone(key)
            self.assertNotIn("--approve", args)
            self.assertNotIn("--save", args)
            return invoke(binary, args)

        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(monitor, "invoke", side_effect=offline),
        ):
            folder = Path(tmp) / "export"
            demo = monitor.reproduce(BIN, output=folder)
            self.assertEqual(json.loads((folder / "manifest.json").read_bytes()), demo)
            for week in demo["weeks"]:
                for route in week["routes"]:
                    for key, extension in (
                        ("plan", ".plan.json"),
                        ("records", ".jsonl"),
                        ("score", ".score.json"),
                    ):
                        path = folder / (route["files"] + extension)
                        digest = monitor.hashlib.sha256(path.read_bytes()).hexdigest()
                        self.assertEqual(route["sha256"][key], digest)
            with self.assertRaises(FileExistsError):
                monitor.reproduce(BIN, output=folder)
            directory = Path(tmp) / "observatory"
            directory.mkdir()
            page = directory / "index.html"
            src = monitor.DOCS / "observatory"
            (directory / "recipe.json").write_bytes((src / "recipe.json").read_bytes())
            text = (src / "index.html").read_text()
            page.write_text(text.replace(monitor.DEMO, monitor.DEMO + " "))
            with patch.object(monitor, "build_examples", return_value=demo):
                with self.assertRaises(ValueError):
                    monitor.reproduce(BIN, root=Path(tmp))
                monitor.reproduce(BIN, rebuild=True, root=Path(tmp))
                self.assertEqual(page.read_text(), text)

    def test_public_flags_check_the_plan_without_releasing_responses(self):
        if not BIN:
            self.skipTest("pass --bin for CLI integration")
        row = dict(
            model="example/model",
            provider="mock",
            expected_provider="Mock",
            effort="default",
        )
        args = monitor.route_args(row)
        preview = monitor.invoke(BIN, args)
        data = monitor.invoke(BIN, ["--demo", "--format", "json"])
        preview["approval"] = "private-token"
        preview["expires"] = 99999999
        data["items"][0]["raw"] = "private-text"
        data["items"][0]["diagnosis"]["detail"] = "private-detail"
        evidence = monitor.evidence(preview, data, row, False)
        self.assertNotIn("private", json.dumps(evidence))
        self.assertEqual(set(evidence), {"plan_sha256", "task_flags"})
        measured = dict(
            **row,
            **evidence,
            state="complete",
            signature=data["signature"],
            **{k: data[k] for k in monitor.METRICS},
        )
        snapshot = dict(
            pack=monitor.PACK, date="2026-01-05", reverse=False, routes=[measured]
        )
        monitor.validate(snapshot)
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            folder = root / "observatory"
            folder.mkdir()
            page = folder / "index.html"
            page.write_text(monitor.START + "[]" + monitor.END)
            monitor.publish(snapshot, root)
            self.assertNotIn("private", page.read_text())
            path = root / "verified.json"
            monitor.verify_plan(BIN, "2026-01-05/1", path, root)
            self.assertEqual(
                monitor.hashlib.sha256(path.read_bytes()).hexdigest(),
                evidence["plan_sha256"],
            )
            page.write_text(page.read_text().replace(evidence["plan_sha256"], "0" * 64))
            with self.assertRaises(ValueError):
                monitor.verify_plan(BIN, "2026-01-05/1", None, root)
        for bad in [0, 1024, False, "private-text", None]:
            measured["task_flags"][0] = bad
            with self.assertRaises(ValueError):
                monitor.validate(snapshot)
        preview = monitor.invoke(BIN, [*args, "--reverse"])
        for i, t in enumerate(data["items"]):
            t["position"] = 8 - i
        reversed_flags = monitor.evidence(preview, data, row, True)
        self.assertNotEqual(evidence["plan_sha256"], reversed_flags["plan_sha256"])
        data["items"][0]["sent"] = "private-text"
        with self.assertRaises(ValueError):
            monitor.evidence(preview, data, row, True)

    def test_native_plan(self):
        if not BIN:
            self.skipTest("pass --bin for CLI integration")
        for row in monitor.expand(fixture()):
            for reverse in (True, False):
                args = monitor.audit_args(
                    row, 800, int(monitor.time.time()) + 3600, reverse
                )
                self.assertNotIn("--approve", args)
                plan = monitor.invoke(BIN, args)
                self.assertEqual((plan["pack"], plan["calls"]), (monitor.PACK, 8))
                self.assertTrue(plan["approval"])
                self.assertIs(plan["reverse"], reverse)
                self.assertEqual(
                    plan["tasks"][0]["id"], "counter-first" if reverse else "third"
                )
        demo = monitor.invoke(BIN, ["--demo", "--format", "json"])
        monitor.check_metrics(demo)
        self.assertEqual(demo["copied_wrong"], 1)

    def test_subprocess_receives_only_approved_key(self):
        with patch.object(monitor.subprocess, "run") as run:
            run.return_value.returncode = 0
            run.return_value.stdout = b"{}"
            with patch.dict(
                monitor.os.environ,
                {"OTHER_SECRET": "secret", "OPENROUTER_API_KEY": "hidden"},
            ):
                monitor.invoke("tapelint", [])
                self.assertEqual(set(run.call_args.kwargs["env"]), {"PATH"})
                monitor.invoke("tapelint", [], "approved-key")
                self.assertEqual(
                    set(run.call_args.kwargs["env"]), {"PATH", "OPENROUTER_API_KEY"}
                )
                self.assertNotIn("approved-key", run.call_args.args[0])
                run.return_value.stdout = b'{"cost":"approved-key"}'
                with self.assertRaises(ValueError):
                    monitor.invoke("tapelint", [], "approved-key")

    def test_weekly_counterbalance(self):
        for stamp in ("2026-12-28", "2027-01-04"):
            day = monitor.date(stamp)
            flag = monitor.reversed_week(day)
            for offset in range(7):
                self.assertEqual(
                    monitor.reversed_week(day + monitor.dt.timedelta(offset)), flag
                )
            self.assertNotEqual(
                monitor.reversed_week(day + monitor.dt.timedelta(7)), flag
            )
        flags = []

        def call(binary, args, key):
            flags.append("--reverse" in args)
            return (
                metrics() if key else dict(pack=monitor.PACK, calls=8, approval="demo")
            )

        snap = monitor.measure(fixture(), "tapelint", "test", call)
        self.assertEqual(flags, [snap["reverse"]] * 4)

    def test_missing_cost_or_stop_field_is_fatal(self):
        for missing in ("cost_micros", "unpriced", "stopped", "pack"):

            def call(binary, args, key):
                if not key:
                    return dict(pack=monitor.PACK, calls=8, approval="demo")
                data = metrics()
                del data[missing]
                return data

            snap = monitor.measure(fixture(), "tapelint", "test", call)
            monitor.validate(snap)
            self.assertEqual([r["state"] for r in snap["routes"]], ["error", "halted"])

    def test_committed_history(self):
        page = monitor.DOCS / "observatory/index.html"
        monitor.history(page.read_text(encoding="utf-8"))

    def test_dry_plan_and_invalid_identifiers(self):
        config = fixture(21)
        with patch.object(monitor, "invoke", side_effect=AssertionError("CLI called")):
            plan = monitor.preview(config)
        self.assertEqual(
            (plan["conditions"], plan["calls"], plan["reserve_micros"]),
            (42, 336, 33600),
        )
        config["routes"][0]["efforts"] = ["low", "low"]
        with self.assertRaises(ValueError):
            monitor.preview(config)
        for field, value in [
            ("model", "--help"),
            ("provider", "a\n#bad"),
            ("provider", "secrets/path/.."),
            ("expected_provider", "<script>"),
        ]:
            config = fixture()
            config["routes"][0][field] = value
            with self.assertRaises(ValueError):
                monitor.preview(config)

    def test_stop_before_next_batch_and_allowlist(self):
        def call(binary, args, key):
            if not key:
                self.assertNotIn("--approve", args)
                return dict(pack=monitor.PACK, calls=8, approval="approved")
            self.assertIn("--approve", args)
            return {**metrics(), "raw": "do-not-store", "provider": "unexpected"}

        cfg = fixture()
        cfg["stop_micros"] = 800
        snap = monitor.measure(cfg, "tapelint", "test", call)
        self.assertEqual([r["state"] for r in snap["routes"]], ["complete", "budget"])
        self.assertNotIn("do-not-store", json.dumps(snap))
        self.assertNotIn("unexpected", json.dumps(snap))
        for override, reason in [
            ({"unpriced": 1}, "unpriced"),
            ({"cost_micros": 801}, "overrun"),
            ({"stopped": "bad"}, "stopped"),
            ({"correct": 42}, "error"),
        ]:

            def fail(binary, args, key):
                return {**call(binary, args, key), **override}

            snap = monitor.measure(fixture(), "tapelint", "test", fail)
            monitor.validate(snap)
            self.assertEqual([r["state"] for r in snap["routes"]], [reason, "halted"])
        cfg["price_until"] = "2020-01-01"
        with patch.object(monitor, "invoke", side_effect=AssertionError("CLI called")):
            snap = monitor.measure(cfg, "tapelint", "test")
        self.assertTrue(all(r["state"] == "expired" for r in snap["routes"]))

    def test_history_rejects_external_content_and_duplicate_week(self):
        def call(binary, args, key):
            return (
                metrics() if key else dict(pack=monitor.PACK, calls=8, approval="demo")
            )

        snap = monitor.measure(fixture(), "tapelint", "test", call)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            directory = root / "observatory"
            directory.mkdir()
            page = directory / "index.html"
            page.write_text(monitor.START + "[]" + monitor.END)
            altered = fixture()
            altered["routes"][0]["model"] = "other/model"
            with self.assertRaises(ValueError):
                monitor.publish(snap, root, altered)
            monitor.publish(snap, root, fixture())
            self.assertEqual(monitor.history(page.read_text()), [snap])
            with self.assertRaises(ValueError):
                monitor.publish(snap, root)
            bad = {**snap, "date": "2099-01-01", "body": "should not leak"}
            with self.assertRaises(ValueError):
                monitor.publish(bad, root)
            self.assertNotIn("should not leak", page.read_text())
            snap["routes"][0]["model"] = "x/<script>"
            with self.assertRaises(ValueError):
                monitor.validate(snap)


def metrics():
    return dict(
        pack=monitor.PACK,
        planned=8,
        sent=8,
        verified=8,
        valid=8,
        exact=8,
        correct=7,
        full=6,
        copied_wrong=1,
        exhausted=0,
        possible_exhaustion=0,
        cost_micros=80,
        unpriced=0,
        signature="preserved",
        stopped=None,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin")
    args, rest = parser.parse_known_args()
    BIN = args.bin
    main(argv=[__file__, *rest])
