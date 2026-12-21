# Score a Verifiers trace with Tapelint

A stock count starts at 8 with 3 units reserved. A reply that reports 9, 3 and 6 is valid JSON, follows the schema and balances internally. The source says 8. In this case `accepted` is 1 and the `correct` reward is 0.

The optional Python adapter uses Prime Intellect's [Verifiers v1 task API](https://github.com/PrimeIntellect-ai/verifiers/blob/v0.5.1/docs/tasksets.md). Use a [Tapelint wheel](../bindings/python/README.md) and `verifiers==0.5.1` in the same Python environment. The example below runs offline with a synthetic reply. It starts no agent, makes no model request and needs no credentials.

```python
import asyncio
import verifiers.v1 as vf
from tapelint.verifiers import TapelintConfig, TapelintTaskset

tasks = TapelintTaskset(TapelintConfig(suite="stock"))
task = next(iter(tasks))
print(task.data.prompt_text)
trace = vf.Trace(
    task=vf.TraceTask.from_task(task),
    agent=vf.AgentInfo(config=vf.AgentConfig()),
    root_reply='{"on_hand":9,"reserved":3,"available":6,"sku":"item-1"}',
    is_completed=True, ok=True,
)
asyncio.run(task.rescore(trace))
assert trace.metrics["accepted"] == 1 and trace.reward == 0
```

Change the reply to `{"on_hand":8,"reserved":3,"available":5,"sku":"item-1"}` to earn 1. A missing required field or malformed JSON scores 0 on both measures. A different key order alone does not change the reward.

## Choose a taskset

Use `suite="stock"` for six inventory cases or `suite="ledger"` for eight signed account changes. The default `variant="original"` uses the declared schema order. Choose `"answer_first"`, `"alphabetical"` or `"all"` to test other layouts. Each task prompt contains the input, instructions and ordered JSON Schema. This is a prompt experiment. It does not enforce a provider's structured output mode.

Loading the taskset checks the reference answers and schema-valid wrong answers against the grader. The model never receives these controls in the prompt. Only the labeled correctness check contributes reward. The acceptance metric measures whether the visible reply meets the schema. Verifiers supplies the final reply via `trace.last_reply`. It does not establish which attempts, token usage or transport errors preceded that answer.

For a saved trace, match `task.key` to `trace.task.key` before calling `await task.rescore(trace)`. Rescoring replaces earlier scores, so work on a copy if you need to keep them. The task key includes a revision of the suite, including labels and checks. Use the same suite revision when rescoring.

Run [the offline integration test](../tests/verifiers_integration.py) with `python tests/verifiers_integration.py` from the checkout. It serializes and restores real Verifiers trace objects and checks reference replies, valid wrong answers, malformed answers and a mismatched trace. It does not launch a training run.
