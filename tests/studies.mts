import { readFileSync } from "node:fs";
import { compare, replay, type Comparison, type Study } from "../bindings/npm/index.js";
const data = (name: string) => readFileSync(new URL("../examples/replay/"+name+".jsonl",import.meta.url),"utf8");
const before = data('before'), after = data('after');
const report: Study = replay(after);
const diff: Comparison = compare(before,after);
if (report.summary.attempts !== 1 || diff.full.loss !== 1 || diff.target.both_pass !== 1) throw Error("study mismatch");
