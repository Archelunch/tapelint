"""Offline Prime Intellect verifiers v1 integration. No agent or service is started."""

import asyncio
import json

import verifiers.v1 as vf

import tapelint as t
from tapelint.verifiers import TapelintConfig, TapelintTaskset


async def check(task, reply, accepted, correct):
    trace = vf.Trace(
        task=vf.TraceTask.from_task(task),
        agent=vf.AgentInfo(config=vf.AgentConfig()),
        root_reply=reply,
        is_completed=True,
        ok=True,
    )
    trace.record_metric("accepted", 99)
    trace.record_reward("correct", 99)
    restored = vf.Trace.model_validate_json(trace.model_dump_json())
    await task.rescore(restored)
    assert restored.metrics["accepted"] == accepted
    assert restored.rewards["correct"].score == restored.reward == correct
    return restored


async def main():
    for name in ("stock", "ledger"):
        config = t.suite(name)
        items = t.plan(**config)["tasks"]
        labels = {row["id"]: row["expected"] for row in config["dataset"]}
        tasks = list(TapelintTaskset(TapelintConfig(suite=name, variant="all")))
        assert len(tasks) == len(items) == len({task.key for task in tasks})
        assert len(list(TapelintTaskset(TapelintConfig(suite=name)))) == len(labels)
        negatives = 0
        for item, task in zip(items, tasks):
            data = task.data
            assert data.slot == item["slot"] and data.receipt_key == item["key"]
            prompt, schema = data.prompt_text.rsplit("\n", 1)
            assert prompt.startswith(item["prompt"]) and "expected" not in prompt
            assert schema == json.dumps(item["schema"], separators=(",", ":"))
            await check(task, json.dumps(labels[item["id"]]), 1, 1)
            for control in config["controls"]:
                if control["id"] == item["id"]:
                    assert not control["should_pass"]
                    await check(task, json.dumps(control["output"]), 1, 0)
                    negatives += 1
        assert negatives == 2 * len(config["variants"])
        for invalid in ("not JSON", "{}", "", '{"x":1,"x":2}'):
            await check(tasks[0], invalid, 0, 0)
        other = await check(tasks[0], "{}", 0, 0)
        try:
            await tasks[1].rescore(other)
        except vf.TaskError:
            pass
        else:
            raise AssertionError("rescored a trace against the wrong task")
        print(f"{name}: {len(tasks)} gold, {negatives} valid wrong, 4 invalid")


if __name__ == "__main__":
    asyncio.run(main())
