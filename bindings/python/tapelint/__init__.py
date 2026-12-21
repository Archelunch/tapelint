"""In-process structured reply checks. Pass ordered JSON text to preserve evidence."""

import json
import re
from pathlib import Path
from typing import Callable, Iterable, Literal, Optional, TypedDict, Union, Any
from html import escape
from ._native import evaluate_json, study_json, audit_json, experiment_json

Verdict = Literal["pass", "fail", "unknown", "not_applicable"]


class Report(TypedDict):
    version: int
    id: str
    variant: str
    replicate: int
    index: int
    delivery: Verdict
    parse: Verdict
    schema: Verdict
    target: Verdict
    full: Verdict
    application: Verdict
    application_target: Verdict
    balance: Verdict
    order: Verdict
    trace: dict
    diagnosis: dict
    diff: list[str]
    invalid: list[str]
    broken: list[str]
    reason: Optional[str]
    checks: dict[str, bool]


Check = tuple[str, int, Callable[[str], bool]]


_ABSENT = object()
Row = Union[str, dict]
Records = Union[Row, Iterable[Row]]


def _json(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":"))


def _line(row: Row) -> str:
    if isinstance(row, dict):
        return _json(row)
    if not isinstance(row, str):
        raise TypeError("expected a record or JSON text. Use load(path) to read a file")
    if not row.lstrip().startswith("{"):
        raise ValueError("expected JSON object text. Use load(path) to read a file")
    return row


def _text(records: Records) -> str:
    if isinstance(records, (str, dict)):
        return _line(records)
    if not isinstance(records, Iterable):
        raise TypeError("expected records or JSONL text. Use load(path) to read a file")
    lines = []
    size = 0
    for row in records:
        line = _line(row)
        size += len(line.encode()) + 1
        if size > 128 * 1024**2 or len(lines) >= 50000:
            raise ValueError("split the study into smaller files")
        lines.append(line)
    return "\n".join(lines)


def load(path: Union[str, Path]) -> str:
    """Read ordered JSONL text without parsing, repairing or normalizing it."""
    with Path(path).open("rb") as f:
        data = f.read(128 * 1024**2 + 1)
    if len(data) > 128 * 1024**2:
        raise ValueError("split the study into smaller files")
    return data.decode("utf-8")


class Case:
    """A stable case definition shared by independent attempts and retries."""

    def __init__(
        self,
        id: str,
        schema: Union[dict, bool],
        *,
        expected: Any = _ABSENT,
        targets: Iterable[str] = (),
        balance: Optional[str] = None,
        input_ref: Optional[str] = None,
    ):
        if isinstance(targets, str):
            raise TypeError("targets must be a list of JSON pointers")
        self.definition: dict = dict(id=id, schema=schema, targets=list(targets))
        if expected is not _ABSENT:
            self.definition["expected"] = expected
        if balance is not None:
            self.definition["balance"] = balance
        if input_ref is not None:
            self.definition["input_ref"] = input_ref

    def attempt(
        self,
        raw: Optional[str] = None,
        *,
        index: int = 0,
        replicate: int = 0,
        **metadata: Any,
    ) -> dict:
        if raw is not None and not isinstance(raw, str):
            raise TypeError(
                "raw must be the original reply text. Pass parsed values as application"
            )
        attempt = dict(metadata, index=index, replicate=replicate, raw=raw)
        return dict(version=1, case=self.definition, attempt=attempt)


def evaluate(
    record: Optional[Row] = None,
    checks: Iterable[Check] = (),
    *,
    response: Optional[str] = None,
    schema: Optional[Union[dict, bool]] = None,
    expected: Any = _ABSENT,
    targets: Iterable[str] = (),
) -> Report:
    """Check one saved record or supply response text and a schema directly."""
    if record is None:
        if response is None or schema is None:
            raise TypeError("provide a record or both response and schema")
        record = Case("reply", schema, expected=expected, targets=targets).attempt(
            response
        )
    elif (
        response is not None or schema is not None or expected is not _ABSENT or targets
    ):
        raise TypeError("supply either a record or individual fields")
    record = _line(record)
    result: Report = json.loads(evaluate_json(record))
    for name, version, check in checks:
        key = f"{name}@{version}"
        if (
            not re.fullmatch(r"[A-Za-z0-9._-]+", name)
            or type(version) is not int
            or not 1 <= version <= 4294967295
            or key in result["checks"]
        ):
            raise ValueError("invalid or duplicate check")
        passed = check(record)
        if type(passed) is not bool:
            raise TypeError("expected boolean verdict")
        result["checks"][key] = passed
    return result


def main() -> int:
    import sys
    from ._native import cli

    return cli(sys.argv)


class Study(TypedDict):
    version: int
    summary: dict[str, float]
    reports: list[Report]
    cases: list[dict]
    routes: list[dict]
    metadata: list[dict]


class Comparison(dict):
    """A JSON-compatible result. All pair details stay available by key."""

    def summary(self) -> dict:
        return {k: v for k, v in self.items() if k != "pairs"}

    def regressions(self) -> list[dict]:
        if "comparisons" in self:
            rows = []
            for c in self["comparisons"]:
                details = {(d["id"], d["replicate"]): dict(d) for d in c["losses"]}
                for loss in c["correctness"]["losses"]:
                    item = details.setdefault((loss["id"], loss["replicate"]), dict(loss))
                    item["correctness_loss"] = loss
                rows.extend(dict(d, schema_variant=c["schema_variant"]) for d in details.values())
            return rows
        return [
            pair
            for pair in self["pairs"]
            if any(
                pair.get(metric) == "loss"
                for metric, value in self.items()
                if isinstance(value, dict) and "loss" in value
            )
        ]

    def export(self, path: Union[str, Path]) -> None:
        """Write a new local HTML or JSON report. No raw model text is included."""
        path = Path(path)
        text = json.dumps(self, ensure_ascii=False, indent=2)
        if path.suffix == ".html":
            text = (
                '<!doctype html><meta charset="utf-8"><title>Tapelint comparison</title>'
                "<h1>Tapelint comparison</h1><pre>" + escape(text) + "</pre>"
            )
        elif path.suffix != ".json":
            raise ValueError("use .html or .json")
        _save(path, text)


def _save(path: Union[str, Path], text: str) -> None:
    import os

    with open(
        path, "x", encoding="utf-8", opener=lambda p, flags: os.open(p, flags, 0o600)
    ) as f:
        f.write(text)


def replay(records: Any, *, config: Optional[dict] = None,
           providers: Optional[dict] = None) -> Union[Study, dict]:
    """Summarize a record, an iterable of records or JSONL text."""
    if providers is not None:
        if config is None:
            raise ValueError("journal replay requires config")
        return _batch(config, providers, records, offline=True)
    if config is not None:
        return _experiment("score", config=_config(config), records=_receipts(records))
    return json.loads(study_json(_text(records)))


inspect = replay


def compare(
    before: Records,
    after: Records,
    *,
    config: Optional[dict] = None,
    identity: bool = False,
    varying: Optional[str] = None,
    checks: Optional[Iterable[str]] = None,
) -> Comparison:
    """Compare two studies. Select a single experimental factor and explicit CI checks."""
    if config is not None:
        if identity or varying is not None or checks is not None:
            raise ValueError("experiment comparison uses the frozen design")
        return Comparison(compare_runs(before, after, **config))
    if checks is not None:
        if isinstance(checks, str):
            raise TypeError("checks must be a list of metric names")
        checks = list(checks)
        if not checks:
            raise ValueError("choose at least one check or omit checks")
    options = _json(dict(identity=identity, varying=varying, checks=checks or []))
    return Comparison(json.loads(study_json(_text(before), _text(after), options)))


class Capture:
    """Explicit capture only. Call record before the framework alters the reply."""

    def __init__(self):
        self.records: list[str] = []

    def __enter__(self) -> "Capture":
        return self

    def __exit__(self, *args: Any) -> None:
        pass

    def record(self, case: Case, raw: Optional[str] = None, **kwargs: Any) -> None:
        self.records.append(_line(case.attempt(raw, **kwargs)))

    def inspect(self) -> Study:
        return replay(self.records)

    def save(self, path: Union[str, Path]) -> None:
        self.inspect()
        _save(path, _text(self.records) + "\n")


def capture() -> Capture:
    return Capture()


def demo() -> dict:
    """Score eight synthetic controls offline, including one consistent wrong answer."""
    return json.loads(audit_json("null"))


def audit(
    *,
    model: str,
    provider: str,
    provider_name: Optional[str] = None,
    effort: str = "default",
    records: Optional[Records] = None,
) -> dict:
    """Build a fixed request plan or score matching saved attempts. Never sends data."""
    config = dict(
        model=model,
        provider=provider,
        provider_name=provider if provider_name is None else provider_name,
        effort=effort,
    )
    return json.loads(audit_json(_json(config), None if records is None else _text(records)))


def _snapshot(value: Any) -> Any:
    """Isolate JSON data before invoking user callbacks."""
    return json.loads(_json(value))


def _experiment(op: str, **kwargs: Any) -> Any:
    return json.loads(experiment_json(_json(dict(op=op, **kwargs))))


def suite(name: str) -> dict:
    """Return a fresh, editable experiment configuration."""
    return _experiment("suite", name=name)


def _as_json(value: Any) -> Any:
    if hasattr(value, "model_dump"):
        return value.model_dump(mode="json", by_alias=True, exclude_unset=True)
    return value


def capture_response(kind: str, body: Any, *, request: Any = _ABSENT,
                     application: Any = _ABSENT) -> dict:
    """Extract the visible answer from a saved provider envelope or SDK object."""
    text = body if isinstance(body, str) else _json(_as_json(body))
    metadata = {} if request is _ABSENT else {"request": _as_json(request)}
    attempt = _experiment("capture", kind=kind, body=text, **metadata)
    if application is not _ABSENT:
        attempt["application"] = _as_json(application)
    return attempt


def _config(options: dict) -> dict:
    config = dict(options)
    data = config.get("dataset")
    if isinstance(data, Path):
        config["dataset"] = load(data)
    elif data is not None and not isinstance(data, (str, list)):
        config["dataset"] = list(data)
    schema = config.get("schema")
    if hasattr(schema, "model_json_schema"):
        config["schema"] = schema.model_json_schema()
    return _snapshot(config)


def _batch(config, providers, checkpoint, **params):
    args = {k: v for k, v in params.items() if v is not None}
    if "save" in args:
        args["save"] = str(args["save"])
    if isinstance(checkpoint, Path):
        checkpoint = load(checkpoint)
    return _experiment("batch", config=_config(config), providers=providers,
                       checkpoint=[] if checkpoint is None else checkpoint, **args)


def profile_receipts(checkpoint: Any, *, config: dict, providers: dict, profile: str) -> list[dict]:
    """Restore private receipts for one profile from a journal without dispatch."""
    if not isinstance(profile, str):
        raise TypeError("expected a profile name")
    return _batch(config, providers, checkpoint, offline=True, profile=profile)


def validate_grader(**config: Any) -> dict:
    """Test references and declared controls without calling inference."""
    return _experiment("validate", config=_config(config))


def to_study(records: Any, *, config: dict, variant: Optional[str] = None) -> list[dict]:
    """Select a variant when exporting standalone Study records."""
    return _experiment("study_records", config=_config(config), records=_receipts(records),
                       variant=variant)


def plan(*, provider: Optional[dict] = None, providers: Optional[dict] = None,
         checkpoint: Any = None, concurrency: Optional[int] = None,
         stop_micros: Optional[int] = None, **options: Any) -> dict:
    """Preview tasks or exact provider requests without sending them."""
    if providers is not None:
        if provider is not None:
            raise ValueError("choose provider or providers")
        return _batch(options, providers, checkpoint, concurrency=concurrency, stop_micros=stop_micros)
    if any(v is not None for v in (checkpoint, concurrency, stop_micros)):
        raise ValueError("batch settings require providers")
    return _experiment("plan" if provider is None else "provider",
                       config=_config(options), provider=provider)


def detect(provider: dict, *, approve: Optional[str] = None) -> dict:
    """Preview local capability checks. Pass the reviewed token to execute."""
    auth = {} if approve is None else {"approve": approve}
    return _experiment("detect", provider=provider, **auth)


def _receipt(task: dict, prediction: Any) -> dict:
    attempt = {"raw": prediction} if isinstance(prediction, str) else prediction
    if not isinstance(attempt, dict):
        raise TypeError("return raw text or an attempt object, use arun for async callbacks")
    return {"slot": task["slot"], "key": task["key"], "attempt": _snapshot(attempt)}


def run(*, predict: Optional[Callable] = None, records: Any = None,
        provider: Optional[dict] = None, approve: Optional[str] = None,
        providers: Optional[dict] = None, checkpoint: Any = None,
        concurrency: Optional[int] = None, stop_micros: Optional[int] = None,
        save: Optional[Union[Path, str]] = None,
        scorers: Optional[dict[str, Callable]] = None,
        keep_records: bool = False, **options: Any) -> dict:
    """Score one source of predictions. Custom callbacks run in your process."""
    if sum(x is not None for x in (predict, records, provider, providers)) != 1:
        raise ValueError("choose exactly one of predict, records, provider or providers")
    if providers is not None:
        if approve is None or scorers or keep_records:
            raise ValueError("batches require approval, declarative checks and return a checkpoint")
        return _batch(options, providers, checkpoint, concurrency=concurrency,
                      stop_micros=stop_micros, approve=approve, save=save)
    if any(v is not None for v in (checkpoint, concurrency, stop_micros, save)):
        raise ValueError("batch settings require providers")
    if (provider is None) != (approve is None):
        raise ValueError("provider execution requires approval from plan")
    config = _config(options)
    tasks = _experiment("plan", config=config)["tasks"] if predict is not None or scorers else []
    execution = None
    if predict is not None:
        records = [_receipt(task, predict(_snapshot(task))) for task in tasks]
    elif provider is not None:
        execution = _experiment("provider", config=config, provider=provider, approve=approve)
        records = execution.pop("receipts")
    else:
        records = _receipts(records)
        if scorers or keep_records:
            records = _experiment("normalize", config=config, records=records)
    grades = None
    if scorers:
        by_key = {t["key"]: t for t in tasks}
        grades = {}
        for row in records:
            if not isinstance(row, dict) or row.get("key") not in by_key or "attempt" not in row:
                raise ValueError("mismatched receipt")
            key = row["key"]
            grades[key] = {
                name: fn(_snapshot(by_key[key]), _snapshot(row["attempt"]))
                for name, fn in scorers.items()
            }
    result = _experiment("score", config=config, records=records, grades=grades)
    if execution is not None:
        result["execution"] = execution
    if keep_records:
        result["records"] = records
    return result


async def arun(*, predict: Optional[Callable] = None, **options: Any) -> dict:
    """Await predictions in planned order or run native dispatch off the event loop."""
    import asyncio
    if predict is None:
        return await asyncio.to_thread(run, **options)
    if any(options.get(k) is not None for k in ("provider", "providers", "records", "approve")):
        raise ValueError("predict cannot be combined with provider, records or approval")
    scoring = {k: options.pop(k) for k in ("scorers", "keep_records") if k in options}
    config = _config(options)
    records = [_receipt(t, await predict(_snapshot(t))) for t in plan(**config)["tasks"]]
    return run(records=records, **scoring, **config)


def _receipts(records: Any) -> list:
    if isinstance(records, Path):
        records = load(records)
    return _experiment("lines", text=records) if isinstance(records, str) else _snapshot(list(records))


def compare_runs(baseline: Any, candidate: Any, **options: Any) -> dict:
    """Compare two sets of receipts with the same dataset and declarative checks."""
    return _experiment("compare_runs", config=_config(options),
                       baseline=_receipts(baseline), candidate=_receipts(candidate))

# The instrumentation helpers use the Case and Capture classes defined above.
from .instrument import Instrument as Instrument, instrument as instrument  # noqa: E402
