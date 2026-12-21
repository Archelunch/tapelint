# Catch a failure hidden by a successful retry

A refund should be 7. The first reply contains a string, the retry returns 7, and an application conversion stores 8. If you keep only the final parsed reply, the test passes.

## See the two failures offline

From a checkout with the [Python package](../bindings/python/README.md) installed, run this in a fresh directory. It needs no framework, API key or network.

```python
import tapelint as t

case = t.Case(
    id="refund-1",
    schema={"type": "object", "required": ["total"],
            "properties": {"total": {"type": "integer"}}},
    expected={"total": 7}, targets=["/total"],
)
with t.capture() as run:
    run.record(case, '{"total":"wrong"}', index=0)
    run.record(case, '{"total":7}', index=1, application={"total": 8})
    first, last = run.inspect()["reports"]
    assert first["invalid"] == ["/total"]
    assert last["full"] == "pass" and last["application"] == "fail"
    run.save("refund.jsonl")
```

Run `tapelint inspect refund.jsonl`. The first attempt fails schema validation at `/total`. The retry passes. The change at `reply → application` tells you to check the conversion that ran after the retry.

## Capture attempts from your own application

Choose **one** integration below. These snippets hook into a configured application. Running your predictor can send real requests and incur charges. The [loopback test](../tests/trace_roundtrip.py) contains runnable examples using synthetic responses only.

Use one recorder per case and replicate, with a dedicated client for one serial sequence of attempts. Keep the application's retry policy. Tapelint only observes. Pass the JSON value your application actually used to `finish`. If nothing was consumed, call `finish()` without an argument. This closes the recorder and returns an ordinary capture with `inspect()` and `save(path)`.

### PydanticAI with native JSON output

Use the Python case above. In your async function, pass a client with the hooks to your existing OpenAI provider. Keep your model, provider settings, output type and retry count. This example assumes `Reply` is your Pydantic result type and `consume` returns the JSON value used downstream.

```python
import httpx2
from pydantic_ai import Agent, NativeOutput
from pydantic_ai.models.openai import OpenAIChatModel
from pydantic_ai.providers.openai import OpenAIProvider

trace = t.instrument(case)
async with httpx2.AsyncClient(event_hooks=trace.async_hooks()) as client:
    provider = OpenAIProvider(http_client=client, **provider_settings)
    model = OpenAIChatModel(model_name, provider=provider)
    agent = Agent(model, output_type=NativeOutput(Reply), retries=1)
    result = await agent.run(question)
    run = trace.finish(consume(result.output.model_dump(mode="json")))
run.save("pydantic.jsonl")
```

### DSPy with a synchronous lm15 engine

Wrap an existing `dspy.lm15.OpenAILM` or `OpenAIChatLM` instance. The wrapper borrows its transport. The original engine stays under your control. Use your usual predictor and any application retries inside the same context. DSPy reads schema support from the custom engine. The test engine declares `supports_response_schema = True` and includes `"response_format"` in `supported_params`. Only declare capabilities your endpoint actually supports. Without these hints, DSPy may send instructions alone. Inspect the captured request before comparing runs.

```python
import dspy

trace = t.instrument(case)
lm = dspy.LM(model_name, engine=trace.dspy_engine(engine), cache=False)
with dspy.context(lm=lm, adapter=dspy.JSONAdapter()):
    result = predict(question=question)
run = trace.finish(consume({"total": result.total}))
run.save("dspy.jsonl")
```

Turn caching off for this trial. A cache hit never reaches the transport. The [DSPy example](../tests/trace_roundtrip.py) retries a parse failure in application code.

### Ax with a dedicated fetch wrapper

Use the wrapper in the model's `options.fetch`. If you already provide a fetch function, pass it to `trace.fetch(existingFetch)`. The wrapper reads a clone of the response.

```js
import { ai } from "@ax-llm/ax";
import { Case, instrument } from "tapelint";

const task = new Case({
  id: "refund-1", expected: {total: 7}, targets: ["/total"],
  schema: {type: "object", required: ["total"], properties: {total: {type: "integer"}}}
});
const trace = instrument(task);
const model = ai({...settings, options: {
  ...settings.options, stream: false, fetch: trace.fetch()
}});
const result = await app.forward(model, {question}, {stream: false});
const run = trace.finish(consume(result));
run.save("ax.jsonl");
```

See the [complete Ax example](../tests/frameworks/ax.mts). To test all three frameworks locally, install the [test dependencies](build.md) and run `python tests/trace_roundtrip.py --offline` from the checkout. The test compares captured text and schema with the local server's independent log, including the failed attempt, and checks that the CLI agrees with the SDK.

## What the hooks preserve

The supported path is one visible text reply from non-streaming OpenAI Chat Completions or Responses. Each request gets a zero-based attempt index. Hooks retain the model, selected settings, outbound schema, original assistant string, status and available usage. Failed requests remain in the capture. Unrecognized envelopes are marked `unsupported_response`. Streaming, tool results, parallel candidates and multi-step agents need separate capture. Never present a serialized parsed value as the original text.

Request headers, URLs, prompts and instructions are excluded. Schemas, answers, application values and case definitions can still contain private data. Review them before sharing. No global client is patched. For existing non-streaming Chat Completions logs, see [the saved log importer](evaluation.md#capture-a-reply).

Keep a baseline and rerun the same case IDs with the candidate. Use `tapelint compare baseline.jsonl candidate.jsonl --strict` in CI. Check [comparison policy](evaluation.md#compare-retries) for the difference between a regression and an existing failure.
