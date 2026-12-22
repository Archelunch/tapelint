# Tapelint for Node.js

A withdrawal of seven units is rejected because only five are available. The model reports five units left, but its ledger records a change of −7. A test of the total passes. Replaying the transactions would leave −2 units.

Tapelint checks saved model replies against your schema and reference data. It reports differences at individual JSON paths. The evaluator runs locally without API keys, model calls or inference fees.

For Node.js 18+, [build from source](https://github.com/Archelunch/tapelint/blob/main/docs/build.md#nodejs-from-source) or run `npm install tapelint` once the package is available on npm. Try `npx tapelint audit --demo`. Keep optional dependencies enabled for the native module and CLI. TypeScript declarations are included.

```js
const { Case, replay, compare } = require("tapelint");

const task = new Case({
  id: "withdrawal", schema: { type: "object" },
  expected: { total: 5, delta: 0 }, targets: ["/total"]
});
const before = [task.attempt('{"total":5,"delta":0}')];
const after = [task.attempt('{"total":5,"delta":-7}')];
console.log(replay(after).reports[0].diff); // ["/delta"]
const change = compare(before, after);
console.log(change.target.both_pass, change.full.loss); // 1 1
```

Each line of JSONL contains one case and one attempt. Use `load(path)` to read a file, or pass an iterable of records directly. Preserve the original reply before a parser or a framework changes it.

- `evaluate` checks one record. For a quick schema check use `evaluate({response: raw, schema})`.
- `replay` checks a whole run. It keeps failed attempts and groups retries so you can see both the first and last outcome.
- `compare` pairs two runs by case ID and replicate number. A gain means a failure became a pass. A loss means a pass became a failure. Missing cases and exclusions have separate counts.

Here the total passed in both runs. The candidate introduced a new error at `/delta`. Without a reference you can still test schema validity and inspect key order. Answer correctness needs a reference or a check you supply.

Use `const run = capture()` and call `run.record(task, raw, {index: 0})` at the point where the reply arrives. Capture only records explicit calls. Use `run.inspect()` in memory or `run.save(path)` for a new file. Keep retries as separate attempts. The comparison reports `first_target` and final `target` separately.

See the [record format and comparison rules](https://github.com/Archelunch/tapelint/blob/main/docs/evaluation.md) for retries, schema changes, local diagnostics and optional hosted tests. Live requests can incur charges. Keep captured data and generated reports private.

## Static checks

The evaluator runs in process. The separate `check` helper launches the CLI. For example, `require("tapelint").check(["schema.json"], { strict: true })` returns the exit status, report and stderr.

The launcher looks for `TAPELINT_BIN`, the matching platform package, a Cargo build in a source checkout and finally the system PATH. See the [source build instructions](https://github.com/Archelunch/tapelint/blob/main/docs/build.md).

## Try the offline audit

```js
const { demo, audit } = require("tapelint");
const result = demo();
console.log(result.valid, result.copied_wrong); // 8 1
const route = {model:"example/model", provider:"mock", provider_name:"Mock"};
const plan = audit(route);
console.log(plan.calls); // 8
```

Send only each task's request through your client if desired. Use
`audit({...route, records})` to score [matching JSONL receipts](https://github.com/Archelunch/tapelint/blob/main/docs/audit.md).
Both library calls run offline.

## Run your own predictor

```js
import { run } from "tapelint";

const report = await run({
  dataset: [{id: "one", input: {count: 3}, expected: {count: 3}}],
  schema: {type: "object"},
  predict: async task => JSON.stringify(task.input)
});
console.log(report.passed);
```

Use an ES module. Replace the example with a function that returns the original response string or a captured attempt. See [experiments](https://github.com/Archelunch/tapelint/blob/main/docs/experiments.md) for editable suites, direct providers and comparison reports. Your own callbacks can incur charges.
