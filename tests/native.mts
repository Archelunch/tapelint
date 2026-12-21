import { evaluate, type Report } from "../bindings/npm/index.js";
import { readFileSync } from "node:fs";
const line = readFileSync(new URL("../examples/replay/after.jsonl", import.meta.url), "utf8");
const result: Report = evaluate(line, [["stock", 1, () => true]]);
if (result.balance !== "fail" || !result.checks["stock@1"]) throw Error("native verdict");
