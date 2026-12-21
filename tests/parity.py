"""Exercise native imports with no CLI on PATH, using the Rust CLI as the oracle."""

from pathlib import Path
import json, os, shutil, subprocess, sys, tempfile

root = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(root / "bindings/python"))
import tapelint

os.chdir(root)


def sample(i, raw, expected):
    schema = {
        "$defs": {"n": {"type": ["null", "integer"]}},
        "properties": {"x": {"$ref": "#/$defs/n"}, "名": {"type": "array"}},
    }
    return {
        "version": 1,
        "case": {
            "id": str(i),
            "schema": schema,
            "expected": expected,
            "targets": ["/x"],
        },
        "attempt": {"raw": raw},
    }


def run(data):
    cli = Path(os.getenv("TAPELINT", root / "target/debug/tapelint"))
    node = shutil.which("node")
    with tempfile.TemporaryDirectory() as d:
        test = Path(d) / "test.jsonl"
        test.write_text("\n".join(data))
        oracle = json.loads(
            subprocess.check_output([cli, "replay", test, "--format", "json"])
        )["reports"]
        original = os.environ["PATH"]
        try:
            os.environ["PATH"] = ""
            assert [tapelint.evaluate(s) for s in data] == oracle
            assert tapelint.evaluate(data[0], [("custom", 1, lambda x: True)])[
                "checks"
            ] == {"custom@1": True}
        finally:
            os.environ["PATH"] = original
        for ext in ("cjs", "mts"):
            script = Path(d) / ("native." + ext)
            module = json.dumps(str(root / "bindings/npm/index.js"))
            head = (
                "const {evaluate}=require(" + module + ");const fs=require('node:fs');"
                if ext == "cjs"
                else "import {evaluate,type Report} from "
                + module
                + ";import fs from 'node:fs';"
            )
            script.write_text(
                head
                + 'const rows=fs.readFileSync(0,"utf8").trimEnd().split("\\n");'
                + ("const result:Report[]=" if ext == "mts" else "const result=")
                + 'rows.map(x=>evaluate(x)); if(!evaluate(rows[0],[["test",1,()=>true]]).checks["test@1"]) throw Error(); console.log(JSON.stringify(result));'
            )
            native = json.loads(
                subprocess.check_output(
                    [node, script], input=test.read_bytes(), env={"PATH": ""}
                )
            )
            assert native == oracle, ext
    print("Native and CLI parity", len(data))


if __name__ == "__main__":
    data = []
    for i, raw in enumerate(
        [
            '{"x":null,"名":[]}',
            '{"名":[{"a":1}],"x":9007199254740993}',
            '{"x":1,"x":2}',
            '{"x":18446744073709551616}',
            '{"x":"7"}',
            "{",
        ]
    ):
        data.append(
            json.dumps(
                sample(i, raw, {"x": 9007199254740993 if i == 1 else None, "名": []})
            )
        )
    run(data)
