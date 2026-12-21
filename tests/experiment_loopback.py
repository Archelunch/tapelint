"""A synthetic Chat Completions service. No credentials, remote hosts or paid traffic."""
import json
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

seen = []
root = Path(__file__).resolve().parents[1]


class Server(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, body):
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(body).encode())

    def do_GET(self):
        assert self.path == "/v1/models"
        self.reply({"data": [{"id": "fixture"}]})

    def do_POST(self):
        assert self.path == "/v1/chat/completions"
        assert not self.headers.get("Authorization")
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert "PRIVATE" not in json.dumps(body)
        props = body["response_format"]["json_schema"]["schema"]["properties"]
        seen.append(list(props))
        raw = json.dumps({k: {"z": 7, "a": True}[k] for k in props})
        self.reply(dict(model="fixture", usage=dict(prompt_tokens=5, completion_tokens=3),
                        choices=[dict(message={"content": raw}, finish_reason="stop")]))


def cli(*args, code=0):
    p = subprocess.run([sys.argv[1], *args], text=True, capture_output=True, timeout=15)
    assert p.returncode == code, (p.stdout, p.stderr)
    return json.loads(p.stdout) if p.stdout else None


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Server) as http:
    threading.Thread(target=http.serve_forever, daemon=True).start()
    profile = dict(kind="local", model="fixture", base_url=f"http://127.0.0.1:{http.server_port}/v1")
    cfg = dict(schema={"type": "object", "properties": {"z": {"type": "integer"}, "a": {"type": "boolean"}},
                       "required": ["z", "a"], "additionalProperties": False},
               dataset=[{"id": "PRIVATE", "input": "Return z seven and a true.", "expected": {"z": 7, "a": True}}],
               variants=["original", "alphabetical"])
    provider, suite, saved = [Path(tmp) / f for f in ("provider.json", "suite.json", "out.jsonl")]
    provider.write_text(json.dumps(profile))
    suite.write_text(json.dumps(cfg))
    detect = ["detect", "--provider", provider]
    approval = cli(*detect)["approval"]
    assert not seen
    capabilities = cli(*detect, "--approve", approval)
    assert all(capabilities[k] for k in ("listed", "strict_json", "order_preserved", "usage"))
    args = ["eval", "--config", suite, "--format", "json"]
    live = [*args, "--provider", provider]
    cli(*live, "--approve", approval, code=2)
    approval = cli(*live)["approval"]
    assert len(seen) == 1
    report = cli(*live, "--approve", approval, "--save", saved, "--strict")
    assert not report.pop("execution")["stopped"] and report["passed"]
    assert seen == [["z", "a"], ["z", "a"], ["a", "z"]]
    cli(*live, "--approve", approval, "--save", saved, code=2)
    assert len(seen) == 3
    assert report == cli(*args, "--records", saved)
    if "--sdk" in sys.argv:
        import tapelint as tl
        assert report == tl.run(**cfg, records=saved)
        assert tl.run(**cfg, provider=profile, approve=approval)["passed"]
        script = """
        const tl=require('./bindings/npm'), fs=require('node:fs');
        const [cfg,profile,records,approve]=process.argv.slice(1);
        const config=JSON.parse(fs.readFileSync(cfg));
        (async()=>{
          const live=await tl.run({...config,provider:JSON.parse(fs.readFileSync(profile)),approve});
          if(!live.passed) throw Error("live failed");
          console.log(JSON.stringify(await tl.run({...config,records:tl.load(records)})));
        })().catch(err=>{console.error(err);process.exitCode=1});
        """
        assert report == json.loads(subprocess.check_output(
            ["node", "-e", script, suite, provider, saved, approval], cwd=root, timeout=15))
        assert len(seen) == 7
    profiles, journal, prefix, resumed, study = [Path(tmp) / f for f in
        ("profiles.json", "journal.jsonl", "prefix.jsonl", "resume.jsonl", "study.jsonl")]
    providers = {"control": profile, "warm": dict(profile, temperature=0.5)}
    profiles.write_text(json.dumps(providers))
    batch = [*args, "--profiles", profiles, "--concurrency", "2"]
    before = len(seen)
    preview = cli(*batch)
    assert preview["calls"] == 4 and len(seen) == before
    cli(*batch, "--approve", preview["approval"], code=2)
    result = cli(*batch, "--approve", preview["approval"], "--save", journal)
    assert result["sent"] == 4 and result["passed"] and len(seen) == before + 4
    extracted = Path(tmp) / "control.jsonl"
    assert cli(*batch, "--records", journal, "--profile", "control", "--export-receipts", extracted) == report
    assert cli(*args, "--records", extracted, "--baseline", saved)["passed"]
    assert journal.stat().st_mode & 0o077 == 0
    assert cli(*batch, "--records", journal) == result
    for command in ("inspect", "replay"):
        assert cli(command, saved, "--config", suite, "--format", "json") == report
        offline = cli(command, journal, "--profiles", profiles, "--config", suite, "--format", "json")
        assert offline == result and offline["concurrency_history"] == [2]
    assert cli("compare", saved, saved, "--config", suite, "--format", "json")["passed"]
    cli(*args, "--records", saved, "--export-study", study, "--variant", "original")
    assert cli("replay", study, "--format", "json")["reports"][0]["full"] == "pass"
    events = journal.read_text().splitlines(keepends=True)
    assert len(events) == 8
    prefix.write_text("".join(events[:2]))
    resume_args = [*batch, "--resume", prefix]
    again = cli(*resume_args)
    assert again["calls"] == 2 and len(seen) == before + 4
    cli(*resume_args, "--approve", preview["approval"], "--save", resumed, code=2)
    partial = cli(*resume_args, "--approve", again["approval"], "--save", resumed, "--strict", code=1)
    assert partial["interrupted"] == 2 and len(seen) == before + 6 and not partial["passed"]
    assert resumed.read_text().startswith(prefix.read_text())
    if "--sdk" in sys.argv:
        opts = dict(**cfg, providers=providers, concurrency=2)
        pyjournal = Path(tmp) / "python.jsonl"
        native = tl.run(**opts, approve=tl.plan(**opts)["approval"], save=pyjournal)
        assert native["passed"] and native.pop("checkpoint") == [json.loads(x) for x in pyjournal.read_text().splitlines()]
        assert tl.inspect(journal, config=cfg, providers=providers)["profiles"] == result["profiles"]
        assert tl.plan(**opts, checkpoint=journal)["calls"] == 0
        control = tl.profile_receipts(journal, config=cfg, providers=providers, profile="control")
        assert control == [json.loads(s) for s in extracted.read_text().splitlines()]
        assert tl.compare(control, saved, config=cfg)["passed"]
        script = """
        const tl=require('./bindings/npm'), fs=require('node:fs');
        const [cfg,ps,journal]=process.argv.slice(1);
        const config=JSON.parse(fs.readFileSync(cfg)), providers=JSON.parse(fs.readFileSync(ps));
        (async()=>{
          const args={...config,providers,concurrency:2};
          const live=await tl.run({...args,approve:tl.plan(args).approval});
          if(!live.passed || live.checkpoint.length!==8) throw Error("batch failed");
          const control=tl.profileReceipts(tl.load(journal),{config,providers,profile:"control"});
          if(!tl.replay(control,{config}).passed) throw Error("profile replay failed");
          console.log(JSON.stringify(tl.replay(tl.load(journal),{config,providers}).profiles));
        })().catch(err=>{console.error(err);process.exitCode=1});
        """
        assert result["profiles"] == json.loads(subprocess.check_output(
            ["node", "-e", script, suite, profiles, journal], cwd=root, timeout=15))
    http.shutdown()
print("Passed local detection, approval, dispatch and receipt replay")
