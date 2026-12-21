"""Inspect local artifacts and exercise an offline install in an empty directory."""

from pathlib import Path
import json, os, re, shutil, subprocess, sys, tarfile, tempfile, zipfile

root = Path(__file__).resolve().parents[1]
packages = Path(os.getenv("TAPELINT_ARTIFACTS", root / "dist")).resolve()
fixture = root / "examples/replay/after.jsonl"
native = next(packages.glob("tapelint-*-*-*.tgz"))
wrapper = next(packages.glob("tapelint-[0-9]*.tgz"))
wheel = next(packages.glob("tapelint-*.whl"))


def inspect(name, body):
    assert ".." not in Path(name).parts and not Path(name).is_absolute()
    assert not re.search(r"(__pycache__|\.pyc|\.env|\.git/)", name), name
    for marker in [
        b"/Users/",
        bytes(str(Path.home()), "utf8"),
        str(root).encode(),
        b"-----BEGIN PRIVATE KEY-----",
    ]:
        if len(marker) > 1:
            assert marker not in body, name
    assert not re.search(rb"\b(sk-or-v1-|ghp_|npm_)[a-zA-Z0-9_-]{24,}", body), name


with zipfile.ZipFile(wheel) as z:
    assert z.testzip() is None
    for n in z.namelist():
        assert n.startswith(("tapelint/", "tapelint-")) and (
            ".dist-info/" in n
            or n.split("/")[-1] in ["__init__.py", "_native.pyi", "py.typed", "instrument.py", "verifiers.py"]
            or re.fullmatch(r"tapelint/_native(\.[a-zA-Z0-9_-]+)*\.(pyd|so)", n)
        ), n
        inspect(n, z.read(n))
for pkg in [wrapper, native]:
    with tarfile.open(pkg) as t:
        for member in t:
            assert member.isfile() and member.name in {
                "package/bin/tapelint",
                "package/bin/tapelint.exe",
                "package/bin/tapelint.js",
                "package/bin/tapelint.node",
                "package/index.js",
                "package/index.d.ts",
                "package/instrument.js",
                "package/instrument.d.ts",
                "package/README.md",
                "package/package.json",
                "package/LICENSE",
            }, member.name
            inspect(member.name, t.extractfile(member).read())

with tempfile.TemporaryDirectory() as d:
    cwd = Path(d)
    env = dict(
        PATH=os.environ["PATH"],
        HOME=d,
        npm_config_offline="true",
        PIP_NO_INDEX="1",
        PYTHONNOUSERSITE="1",
    )

    def run(*args):
        return subprocess.check_output(args, cwd=d, env=env, text=True)

    run(sys.executable, "-m", "venv", "clean")
    folder = cwd / "clean" / ("Scripts" if os.name == "nt" else "bin")
    python = folder / "python"
    run(python, "-m", "pip", "install", "--no-index", "--no-deps", wheel)
    run(
        "npm",
        "install",
        "--offline",
        "--ignore-scripts",
        "--no-fund",
        "--no-audit",
        wrapper,
        native,
    )
    args = ["replay", fixture, "--format", "json"]
    cli = json.loads(run(root / "target/release/tapelint", *args))
    assert cli == json.loads(run(folder / "tapelint", *args))
    assert cli == json.loads(
        run("node", "node_modules/tapelint/bin/tapelint.js", *args)
    )
    expected = cli["reports"][0]
    assert expected["balance"] == "fail" and expected["target"] == "pass"
    assert (
        json.loads(
            run(
                python,
                "-c",
                "import json,sys,tapelint;print(json.dumps(tapelint.evaluate(open(sys.argv[1]).read())))",
                fixture,
            )
        )
        == expected
    )
    assert (
        json.loads(
            run(
                "node",
                "-e",
                'console.log(JSON.stringify(require("tapelint").evaluate(require("fs").readFileSync(process.argv[1],"utf8"))))',
                fixture,
            )
        )
        == expected
    )
    before = fixture.with_name("before.jsonl")
    expect_pair = json.loads(
        run(
            root / "target/release/tapelint",
            "compare",
            before,
            fixture,
            "--format",
            "json",
        )
    )
    node = shutil.which("node")
    env["PATH"] = ""
    py_study = """import json,sys,tapelint as t
a,b=[open(p).read() for p in sys.argv[1:]]
print(json.dumps([t.replay(b),t.compare(a,b)]))
"""
    js_study = """const t=require('tapelint'), fs=require('node:fs');
const [a,b]=process.argv.slice(1).map(p=>fs.readFileSync(p,'utf8'));
console.log(JSON.stringify([t.replay(b),t.compare(a,b)]))"""
    for exe, flag, code in [(python, "-c", py_study), (node, "-e", js_study)]:
        assert json.loads(run(exe, flag, code, before, fixture)) == [cli, expect_pair]
    print(
        "Package contents, Python wheel, npm platform package, Node wrapper and native imports passed"
    )
