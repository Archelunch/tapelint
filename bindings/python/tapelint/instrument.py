"""Case-scoped, opt-in OpenAI JSON capture. No framework import or global hooks."""

from __future__ import annotations

import json
from contextlib import contextmanager
from copy import copy
from typing import Any, Iterator

from . import Case, Capture, _ABSENT, capture_response


def _nested(data: Any, *keys: str) -> Any:
    for key in keys:
        if not isinstance(data, dict):
            return None
        data = data.get(key)
    return data


def _request(body: bytes) -> tuple[str, dict]:
    data = json.loads(body)
    if not isinstance(data, dict) or data.get("stream"):
        raise ValueError("expected a non-streaming JSON request")
    # Do not save URLs, headers, messages, instructions, metadata or tool inputs.
    keep = {
        k: data[k]
        for k in (
            "model",
            "temperature",
            "top_p",
            "top_k",
            "seed",
            "max_tokens",
            "max_output_tokens",
            "max_completion_tokens",
            "reasoning_effort",
        )
        if k in data and isinstance(data[k], (int, float, str))
    }
    reasoning = data.get("reasoning")
    if isinstance(reasoning, dict):
        keep["reasoning"] = {
            k: reasoning[k]
            for k in ("effort", "max_tokens")
            if isinstance(reasoning.get(k), (str, int))
        }
    if "input" in data:
        schema = _nested(data, "text", "format", "schema")
        if schema is not None:
            keep["text"] = {"format": {"schema": schema}}
        return "responses", keep
    schema = _nested(data, "response_format", "json_schema", "schema")
    if schema is not None:
        keep["response_format"] = {"json_schema": {"schema": schema}}
    return "openai", keep


class Instrument:
    """Observe one serial sequence of attempts on a dedicated client."""

    def __init__(self, case: Case, *, replicate: int = 0):
        self._case = case
        self._replicate = replicate
        self._attempts: list[dict] = []
        self._closed = False

    def _start(self, body: bytes) -> tuple[str, dict]:
        kind, request = _request(body)
        # A transport failure can occur before we ever see response headers.
        row = dict(request=request, transport="error")
        self._attempts.append(row)
        return kind, row

    @staticmethod
    def _received(pending: tuple[str, dict], status: int, body: bytes) -> None:
        kind, row = pending
        if 200 <= status < 300:
            try:
                row.update(capture_response(kind, body.decode("utf-8")))
            except ValueError:
                # Never turn a malformed or unsupported envelope into a success,
                # and never raise an exception that can trigger another SDK retry.
                row["transport"] = "unsupported_response"
        row["http"] = status

    def async_hooks(self) -> dict:
        """HTTPX event hooks for a dedicated async client, including failed sends."""
        key = f"tapelint-{id(self)}"

        async def start(request: Any) -> None:
            if not self._closed:
                request.extensions[key] = self._start(request.content)

        async def receive(response: Any) -> None:
            pending = response.request.extensions.pop(key, None)
            if pending and not self._closed:
                self._received(pending, response.status_code, await response.aread())

        return {"request": [start], "response": [receive]}

    def dspy_engine(self, engine: Any) -> Any:
        """Wrap a borrowed synchronous DSPy lm15 OpenAILM or OpenAIChatLM."""
        wrapped = copy(engine)
        wrapped.transport = _Transport(self, engine.transport)
        return wrapped

    def finish(self, application: Any = _ABSENT) -> Capture:
        """Detach, optionally associate the last consumed JSON value, and return a capture."""
        if self._closed:
            raise ValueError("capture already finished")
        if not self._attempts:
            raise ValueError("no attempts captured; check client wiring and caching")
        run = Capture()
        for i, row in enumerate(self._attempts):
            fields = dict(row)
            if i == len(self._attempts) - 1 and application is not _ABSENT:
                fields["application"] = application
            run.record(self._case, index=i, replicate=self._replicate, **fields)
        self._closed = True
        self._attempts.clear()
        return run


def instrument(case: Case, *, replicate: int = 0) -> Instrument:
    return Instrument(case, replicate=replicate)


class _Transport:
    """Observe lm15's buffered read without consuming the body twice."""

    def __init__(self, trace: Instrument, transport: Any):
        self.trace, self.transport = trace, transport

    @contextmanager
    def stream(self, request: Any) -> Iterator[Any]:
        if self.trace._closed:
            with self.transport.stream(request) as response:
                yield response
            return
        pending = self.trace._start(request.body)
        with self.transport.stream(request) as response:
            yield _Response(self.trace, pending, response)


class _Response:
    def __init__(self, trace: Instrument, pending: tuple[str, dict], response: Any):
        self.trace, self.pending, self.response = trace, pending, response

    def __getattr__(self, name: str) -> Any:
        return getattr(self.response, name)

    def read(self) -> bytes:
        body = self.response.read()
        self.trace._received(self.pending, self.response.status, body)
        return body
