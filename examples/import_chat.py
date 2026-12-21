"""Import one non-streaming Chat Completions choice per saved JSONL line."""

import json
import sys

from tapelint import Case, capture


def record(run, row):
    case = Case(**row["case"])
    request = row.get("request", {})
    response = row.get("response") or {}
    http = row["http"]
    choices = response.get("choices", [])
    if 200 <= http < 300 and len(choices) != 1:
        raise ValueError("expected one completion choice per successful response")
    choice = choices[0] if len(choices) == 1 else {}
    message = choice.get("message")
    filtered = choice.get("finish_reason") == "content_filter"
    if not isinstance(message, dict):
        if 200 <= http < 300 and not filtered:
            raise ValueError("missing message object")
        message = {}
    if message.get("tool_calls") or message.get("function_call"):
        raise ValueError("this adapter handles text completions only")
    # Keep the schema and sampling controls. Never copy headers or prompt messages.
    selected = {
        k: request[k]
        for k in ("response_format", "temperature", "seed", "top_p", "top_k")
        if k in request
    }
    fields = {k: row[k] for k in ("index", "replicate", "application") if k in row}
    usage = response.get("usage") or {}
    details = usage.get("completion_tokens_details") or {}
    reasoning = request.get("reasoning") or {}
    run.record(
        case,
        raw=message.get("content"),
        content_state=("absent" if "content" not in message else
                       "null" if message["content"] is None else None),
        http=http,
        transport="refused" if filtered or message.get("refusal") else "ok",
        input_tokens=usage.get("prompt_tokens"),
        output_tokens=usage.get("completion_tokens"),
        reasoning_tokens=details.get("reasoning_tokens", usage.get("reasoning_tokens")),
        cost=usage.get("cost"),
        setting=request.get("reasoning_effort", reasoning.get("effort")),
        cap=reasoning.get("max_tokens"),
        request=selected,
        model=request.get("model"),
        reported_model=response.get("model"),
        provider=response.get("provider"),
        finish=choice.get("finish_reason"),
        limit=request.get("max_completion_tokens", request.get("max_tokens")),
        **fields,
    )


if __name__ == "__main__":
    with capture() as run:
        for line in sys.stdin:
            record(run, json.loads(line))
        run.save(sys.argv[1])
