"""Run actual application adapters against synthetic loopback replies only."""

import asyncio
import json
import os
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from types import SimpleNamespace
from tapelint import Capture, Case, instrument

ROOT = Path(__file__).resolve().parents[1]
requests = []


class Server(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        raw = (
            '{ "total":"wrong" }' if not requests else '{ "total":7, "accepted":true }'
        )
        requests.append((request, raw))
        envelope = dict(
            id="test",
            object="chat.completion",
            created=1,
            model="gpt-4o",
            usage=dict(prompt_tokens=10, completion_tokens=10, total_tokens=20),
            choices=[
                dict(
                    index=0,
                    finish_reason="stop",
                    message=dict(role="assistant", content=raw),
                )
            ],
        )
        if "input" in request:
            envelope.update(
                object="response",
                status="completed",
                output=[
                    dict(
                        type="message",
                        role="assistant",
                        status="completed",
                        content=[dict(type="output_text", text=raw, annotations=[])],
                    )
                ],
                usage=dict(input_tokens=10, output_tokens=10, total_tokens=20),
            )
        body = json.dumps(envelope).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


async def failed_attempts():
    trace = instrument(Case("failed", True))
    hooks = trace.async_hooks()
    for code in [None, 429, 200]:
        request = SimpleNamespace(
            content=b'{"model":"gpt","messages":["private"],"response_format":null}',
            extensions={},
        )
        await hooks["request"][0](request)
        if code is None:
            continue  # No response hook fires when the connection fails.

        async def read():
            return b'{"error":{"message":"private"}}'

        await hooks["response"][0](
            SimpleNamespace(status_code=code, request=request, aread=read)
        )
    run = trace.finish()
    assert "private" not in str(run.records)
    assert [json.loads(s)["attempt"]["transport"] for s in run.records] == [
        "error",
        "error",
        "unsupported_response",
    ]
    assert [r["delivery"] for r in run.inspect()["reports"]] == ["fail"] * 3
    await hooks["request"][0](request)
    assert not request.extensions


def pydantic_app(base, case):
    import httpx2
    from pydantic import BaseModel
    from pydantic_ai import Agent, NativeOutput
    from pydantic_ai.models.openai import OpenAIChatModel
    from pydantic_ai.providers.openai import OpenAIProvider

    class Reply(BaseModel):
        total: int
        accepted: bool

    async def call():
        trace = instrument(case, replicate=2)
        async with httpx2.AsyncClient(event_hooks=trace.async_hooks()) as client:
            provider = OpenAIProvider(
                api_key="fixture", base_url=base, http_client=client
            )
            model = OpenAIChatModel("gpt-4o", provider=provider)
            agent = Agent(model, output_type=NativeOutput(Reply), retries=1)
            result = (await agent.run("Is the total seven?")).output.model_dump()
            return result, trace.finish(dict(result, total=result["total"] + 1))

    return asyncio.run(call())


def ax_app(base, case):
    with tempfile.TemporaryDirectory() as d:
        path = Path(d) / "ax.jsonl"
        result = json.loads(
            subprocess.check_output(
                [
                    "node",
                    ROOT / "tests/frameworks/ax.mts",
                    base,
                    json.dumps(case.definition),
                    path,
                ],
                timeout=25,
            )
        )
        run = Capture()
        run.records = path.read_text().splitlines()
        return result, run


def dspy_app(base, case):
    import dspy

    class Reply(dspy.Signature):
        question: str = dspy.InputField()
        total: int = dspy.OutputField()
        accepted: bool = dspy.OutputField()

    from dspy.lm15 import OpenAILM

    class FixtureEngine(OpenAILM):
        # DSPy only uses native schemas when a custom engine declares support.
        supports_response_schema = True
        supported_params = {"response_format"}

    engine = FixtureEngine(base_url=base, api_key="fixture")
    trace = instrument(case, replicate=2)
    wrapped = trace.dspy_engine(engine)
    assert wrapped is not engine and wrapped.transport is not engine.transport
    lm = dspy.LM("gpt-4o", engine=wrapped, cache=False, num_retries=0)
    with dspy.context(lm=lm, adapter=dspy.JSONAdapter()):
        predict = dspy.Predict(Reply)
        try:
            result = predict(question="Is the total seven?")
        except (ValueError, dspy.utils.exceptions.AdapterParseError):
            assert len(requests) == 1
            result = predict(question="Is the total seven?")
        output = dict(total=result.total, accepted=result.accepted)
        engine.close()
        return output, trace.finish(dict(output, total=result.total + 1))


def trial(app, base):
    requests.clear()
    schema = {
        "type": "object",
        "properties": {"total": {"type": "integer"}, "accepted": {"type": "boolean"}},
        "required": ["total", "accepted"],
    }
    import tapelint

    expected = {"total": 7, "accepted": True}
    case = Case(id=app.__name__, schema=schema, expected=expected, targets=["/total"])
    result, run = app(base, case)
    assert result == expected, result
    assert len(requests) == len(run.records) == 2, run.records
    attempts = [json.loads(line)["attempt"] for line in run.records]
    for i, ((request, raw), row) in enumerate(zip(requests, attempts)):
        # The local server is an independent oracle. Only client hooks produce the rows.
        assert row["raw"] == raw and row["index"] == i and row["replicate"] == 2
        assert row["http"] == 200 and row["output_tokens"] == 10
        assert row["request"]["model"] == request["model"]
        if "input" in request:
            assert (
                row["request"]["text"]["format"]["schema"]
                == request["text"]["format"]["schema"]
            )
        else:
            assert (
                row["request"]["response_format"]["json_schema"]["schema"]
                == request["response_format"]["json_schema"]["schema"]
            )
        assert (
            not {"messages", "input", "instructions", "headers"} & row["request"].keys()
        )
        assert (
            "fixture" not in run.records[i]
            and "Is the total seven?" not in run.records[i]
        )
    assert "application" not in attempts[0] and attempts[1]["application"]["total"] == 8
    experiment = tapelint.run(
        dataset=[dict(id=app.__name__, input="compute", expected=result)],
        schema=schema,
        checks=["full", "application"],
        predict=lambda task: dict(
            request=attempts[1]["request"], raw=attempts[1]["raw"], application=result
        ),
    )
    assert (
        experiment["passed"]
        and experiment["rows"][0]["report"]["trace"]["basis"] == "request"
    )
    with tempfile.TemporaryDirectory() as d:
        path = Path(d) / "app.jsonl"
        run.save(path)
        v = json.loads(
            subprocess.check_output(
                [ROOT / "target/debug/tapelint", "inspect", path, "--format", "json"]
            )
        )
        assert v == run.inspect()
        x, y = v["reports"]
        assert y["application"] == "fail" and y["trace"]["basis"] == "request"
        assert x["schema"] == "fail" and y["full"] == "pass"
        assert y["trace"]["changes"]["reply → application"] == ["/total"]
        print(
            app.__name__,
            len(requests),
            list(requests[0][0]),
            y["trace"]["basis"],
            y["trace"]["first"],
        )


if __name__ == "__main__":
    os.environ.update(
        NO_PROXY="127.0.0.1",
        LITELLM_LOCAL_MODEL_COST_MAP="True",
        PYDANTIC_AI_NO_BANNER="1",
        PYDANTIC_AI_NO_VERSION_CHECK="1",
        DSPY_CACHEDIR=tempfile.mkdtemp(),
    )
    asyncio.run(failed_attempts())
    with HTTPServer(("127.0.0.1", 0), Server) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for app in [pydantic_app, ax_app, dspy_app]:
                if (
                    not sys.argv[1:]
                    or "--offline" in sys.argv
                    or app.__name__ in sys.argv
                ):
                    trial(app, f"http://127.0.0.1:{server.server_port}/v1")
        finally:
            server.shutdown()
