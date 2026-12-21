"""Optional Prime Intellect verifiers v1 tasks. Import only with verifiers installed."""

from __future__ import annotations

import hashlib
import json
from typing import Iterator, Literal

import verifiers.v1 as vf

from . import plan, run, suite, validate_grader

SuiteName = Literal["stock", "ledger"]
Layout = Literal["original", "answer_first", "alphabetical"]


def _revision(config: dict) -> str:
    # Receipt keys identify the prompt and schema. Also bind labels and grading
    # policy so a change to either cannot silently rescore a historic trace.
    return hashlib.sha256(
        json.dumps(config, separators=(",", ":")).encode()
    ).hexdigest()


class TapelintConfig(vf.TasksetConfig):
    suite: SuiteName = "stock"
    variant: Literal[Layout, "all"] = "original"


class TapelintData(vf.TaskData):
    suite: SuiteName
    variant: Layout
    slot: int
    receipt_key: str
    suite_revision: str


class TapelintTask(vf.Task[TapelintData]):
    """Grade only the final visible answer against a bound, labeled suite case."""

    def _row(self, trace: vf.Trace) -> dict:
        if trace.task.key != self.key:
            raise ValueError("trace does not match this task")
        data = self.data
        config = suite(data.suite)
        if _revision(config) != data.suite_revision:
            raise ValueError("suite revision does not match this task")
        receipt = {
            "slot": data.slot,
            "key": data.receipt_key,
            "attempt": {"raw": trace.last_reply},
        }
        result = run(records=[receipt], **config)
        row = result["rows"][data.slot]
        if row["correct"] is None or row["accepted"] is None:
            raise ValueError("missing labeled score for this reply")
        return row

    @vf.metric
    async def accepted(self, trace: vf.Trace) -> float:
        return float(self._row(trace)["accepted"])

    @vf.reward
    async def correct(self, trace: vf.Trace) -> float:
        return float(self._row(trace)["correct"])


class TapelintTaskset(vf.Taskset[TapelintTask, TapelintConfig]):
    """One task per selected schema layout and input. Controls stay out of the prompt."""

    def load(self) -> Iterator[TapelintTask]:
        config = suite(self.config.suite)
        validation = validate_grader(**config)
        if not validation["passed"]:
            raise ValueError(f"suite failed grader controls: {validation['issues']}")
        revision = _revision(config)
        for item in plan(**config)["tasks"]:
            if self.config.variant not in ("all", item["variant"]):
                continue
            schema = json.dumps(
                item["schema"], ensure_ascii=False, separators=(",", ":")
            )
            data = TapelintData(
                id=f"{self.config.suite}/{item['id']}/{item['variant']}",
                prompt=f"{item['prompt']}\nReturn only JSON matching this schema.\n{schema}",
                suite=self.config.suite,
                variant=item["variant"],
                slot=item["slot"],
                receipt_key=item["key"],
                suite_revision=revision,
            )
            yield TapelintTask(data, self.config.task)
