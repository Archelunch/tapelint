"""Verify dispatch, byte order, approval, provenance and replay without an external endpoint."""
import json
import os
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import subprocess
import sys
import tempfile
import threading


def audit(*args, error=False):
    result = subprocess.run(
        [sys.argv[1], "audit", "--format", "json", *args],
        env={**os.environ, "OPENROUTER_API_KEY": "unrelated-hosted-key"},
        capture_output=True,
        timeout=20,
    )
    assert result.returncode == (2 if error else 0), result.stderr
    if not error:
        assert b"unrelated-hosted-key" not in result.stdout
        return json.loads(result.stdout)


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        assert self.path == "/v1/chat/completions"
        assert "Authorization" not in self.headers
        task = tasks[len(received)]
        request = self.rfile.read(int(self.headers["Content-Length"]))
        assert request == json.dumps(task["request"], separators=(",", ":")).encode()
        assert b'"provider"' not in request and b'"expected"' not in request
        received.append(task["id"])
        message = {"content": json.dumps(task["expected"], sort_keys=True)}
        response = dict(model="local-test", choices=[dict(message=message, finish_reason="stop")])
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(response).encode())


with tempfile.TemporaryDirectory() as directory, HTTPServer(("127.0.0.1", 0), Handler) as server:
    received = []
    threading.Thread(target=server.serve_forever, daemon=True).start()
    route = ["--model", "local-test", "--provider", "local"]
    live = [*route, "--base-url", f"http://127.0.0.1:{server.server_port}/v1", "--reverse"]
    preview = audit(*live)
    tasks = preview["tasks"]
    assert not received and preview["calls"] == 8
    approve = ["--approve", preview["approval"]]
    path = Path(directory) / "receipts.jsonl"
    audit(*live, *approve, "--effort", "high", "--save", path, error=True)
    assert not received and not path.exists()
    output = audit(*live, *approve, "--save", path)
    assert received == [t["id"] for t in tasks]
    assert output["signature"] == "alphabetical" and output["full"] == 8
    assert output["exact"] == 1 and output["items"][-1]["position"] == 1
    assert output.pop("reverse")
    assert audit(*route, "--records", path) == output
    audit(*live, *approve, "--save", path, error=True)
    assert len(received) == 8
    server.shutdown()
print("Local audit and exact saved replay passed")
