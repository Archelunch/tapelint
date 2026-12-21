import { ai, ax, f } from "@ax-llm/ax";
import { Case, instrument } from "../../bindings/npm/index.js";
import assert from "node:assert/strict";

const trace = instrument(new Case(JSON.parse(process.argv[3])), {replicate: 2});
const localFetch: typeof fetch = (_url, init) => fetch(process.argv[2] + "/responses", init);
const model = ai({
  name: "openai", apiKey: "fixture",
  options: {stream: false, fetch: trace.fetch(localFetch)}
});
const app = ax(f().input("question", f.string())
  .output("total", f.number()).output("accepted", f.boolean()).useStructured().build());
const result = await app.forward(model, {question: "Is the total seven?"},
  {stream: false, maxRetries: 2});
const run = trace.finish({...result, total: result.total + 1});
assert.equal(run.inspect().reports[1].application, "fail");
run.save(process.argv[4]);
assert.throws(() => trace.finish(), /already finished/);
process.stdout.write(JSON.stringify(result));

// A failed network attempt and an unsupported envelope both remain visible.
// The caller still receives the original exception and unmodified response.
const failures = instrument(new Case({id: "failed", schema: true}));
const error = new Error("offline");
const send = failures.fetch(async () => {throw error;});
await assert.rejects(send("fixture", {body: "{}"}), (e) => e === error);
const bad = failures.fetch(async () => new Response("invalid"));
assert.equal(await (await bad("fixture", {body: "{}"})).text(), "invalid");
assert.deepEqual(failures.finish().inspect().reports.map(r => r.delivery), ["fail", "fail"]);
assert.equal(await (await bad("fixture")).text(), "invalid");
