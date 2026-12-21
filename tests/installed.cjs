// Run from the clean directory containing the installed npm packages.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");

const wrapper = join(process.cwd(), "node_modules", "tapelint");
const { evaluate, replay, compare } = require(wrapper);
const example = name => join(__dirname, "..", "examples", "replay", name + ".jsonl");
const before = readFileSync(example("before"), "utf8");
const after = readFileSync(example("after"), "utf8");
const cli = (...args) => JSON.parse(execFileSync(process.execPath, [
  join(wrapper, "bin", "tapelint.js"), ...args, "--format", "json"
], { encoding: "utf8" }));

const study = replay(after);
assert.deepEqual(study.reports[0], evaluate(after));
assert.deepEqual(study.reports[0].diff, ["/steps/0/delta"]);
assert.deepEqual(study, cli("replay", example("after")));
const diff = compare(before, after);
assert.equal(diff.target.both_pass, 1);
assert.equal(diff.full.loss, 1);
assert.deepEqual(diff, cli("compare", example("before"), example("after")));

const { demo, audit } = require(wrapper);
assert.deepEqual(demo(), cli("audit", "--demo"));
assert.equal(demo().copied_wrong, 1);
assert.equal(audit({model:"example/model",provider:"mock"}).calls, 8);

const tl = require(wrapper);
const receipts = join(__dirname, "..", "examples", "suites", "invoices.jsonl");
tl.run({...tl.suite("invoices"), records: tl.load(receipts)}).then(result => {
  assert.deepEqual(result.summary.map(r => r.passed), [3, 4, 3]);
  assert.deepEqual(result, cli("eval", "--suite", "invoices", "--records", receipts));
}).catch(err => { console.error(err); process.exitCode = 1; });
const config = tl.suite("invoices");
assert.ok(tl.validateGrader(tl.suite("ledger")).passed);
const restored = tl.inspect(tl.toStudy(tl.load(receipts), {config}), {config});
assert.deepEqual(restored, cli("inspect", receipts, "--suite", "invoices"));
assert.equal(restored.summary[0].acceptance.passed, 4);
assert.equal(restored.summary[0].correctness.passed, 3);
assert.equal(typeof tl.instrument, "function");
