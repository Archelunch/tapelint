import { strict as assert } from "node:assert";
import { Case, evaluate, replay, compare, capture } from "../bindings/npm/index.js";
const schema = {type: "object", required:["total"]};
const expected = {total: 5, delta: 0};
const tx = new Case({id:"tx", schema, expected, targets:["/total"]});
const ok = JSON.stringify(expected);
assert.equal(evaluate({response:ok,schema,expected}).full,"pass");
const a = [tx.attempt('{"total":5,"delta":-7}'),tx.attempt(ok,{index:1})];
const b = [tx.attempt('{"total":3,"delta":-7}'),tx.attempt(ok,{index:1})];
assert.equal(replay(b).cases[0].first_target,"fail");
const diff = compare(a,b);
assert.equal(diff.passed,false);
assert.equal(diff.pairs[0].first_full,"both_fail");
assert.equal(diff.pairs[0].conditions?.length,2);
assert.equal(diff.pairs[0].attempts?.length,2);
assert.equal(compare(a,b,{checks:["full","target"]}).passed,true);
assert.equal(compare([tx.attempt(ok,{provider:"a"})],[tx.attempt(ok,{provider:"b"})],{varying:"provider"}).matched,1);
const history = capture();
history.record(tx,ok,{application:{total:4}});
assert.equal(history.inspect().cases[0].eventual_application,"fail");

import { existsSync, mkdtempSync, rmdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
const directory = mkdtempSync(join(tmpdir(),"tapelint-"));
const file = join(directory,"invalid.jsonl");
const bad = capture();
bad.record(tx,ok,{request:{headers:{Authorization:"fixture"}}});
assert.throws(()=>bad.save(file));
assert(!existsSync(file));
rmdirSync(directory);

import { demo, audit } from "../bindings/npm/index.js";
assert.equal(demo().copied_wrong,1);
const route = {model:"example/model", provider:"mock", provider_name:"Mock"};
const task = audit(route).tasks[0];
const control = new Case({id:task.id,schema:task.schema,expected:task.expected});
const row = control.attempt(null,{content_state:"absent",finish:"length",http:200,
  output_tokens:768,reasoning_tokens:768,provider:"Mock",requested:"mock",
  request:task.request,reported_model:"example/model"});
const receipt = audit({...route,records:[row]});
assert.equal(receipt.signature,"incomplete");
assert.equal(receipt.possible_exhaustion,1);
assert.equal(receipt.exhausted,0);
assert.equal(evaluate(row).diagnosis.content_state,"absent");
assert.equal(demo().order_only.exact,false);
assert.equal(receipt.items[0].possible_exhaustion,true);

import { suite, run, plan, detect, captureResponse } from "../bindings/npm/index.js";
const cfg = {dataset:[{id:"one",input:"bill",expected}],prompt:"Compute {input}",
  schema:{...schema,properties:{total:{type:"integer"},delta:{type:"integer"}}},
  variants:["original","reverse"]} as const;
assert.equal(plan(suite("support")).calls,12);
const scored = await run({...cfg, keep_records:true, predict:async t => {
  assert.equal(t.prompt,"Compute bill");
  assert.ok(!("expected" in t));
  return captureResponse("gemini", {candidates:[{content:{parts:[{text:ok}]},finishReason:"STOP"}]},
    {application:expected});
},scorers:{fee:(_,a)=>JSON.parse(a.raw!).delta===0}});
assert.ok(scored.passed && scored.rows[0].checks?.fee);
assert.equal(scored.rows[0].report?.application,"pass");
assert.ok((await run({...cfg,records:scored.records.map(r=>JSON.stringify(r)).join("\n")})).passed);
assert.equal((await run({...cfg,records:scored.records.slice(1)})).passed,false);
const local = {kind:"local",model:"test",base_url:"http://127.0.0.1:8000/v1"} as const;
assert.equal((await detect(local)).calls,2);
assert.ok(plan({...cfg,provider:local}).approval);
await assert.rejects(run({...cfg,provider:local,approve:"bad"}),/approval/);

import {compareRuns} from "../bindings/npm/index.js";
assert.ok(compareRuns(cfg,scored.records,scored.records).passed);
assert.ok(!compareRuns(cfg,scored.records,[]).passed);
const isolated = {dataset:[{id:"snap",input:1,expected:1}],schema:true};
const snap = await run({...isolated, predict:()=>{isolated.dataset[0].expected=9;return "9";},
  keep_records:true, scorers:{mutator:(_,a)=>{a.raw="1";return true;},original:(_,a)=>a.raw==="9"}});
assert.equal(snap.passed,false);
assert.equal(snap.records[0].attempt.raw,"9");
assert.ok(snap.rows[0].checks?.original);
assert.throws(()=>captureResponse("openai",{choices:[{message:{content:ok},finish_reason:"stop"}]},
  {request:{headers:{Authorization:"example"}}}), /credentials/);

import {toStudy, inspect, validateGrader} from "../bindings/npm/index.js";
for (const name of ["stock", "ledger", "support", "inventory", "invoices"]) {
  const config = suite(name);
  const verdict = validateGrader(config);
  assert.ok(verdict.passed && verdict.negative > 0);
  const study = toStudy(scored.records, {config:cfg});
  assert.ok(inspect(study, {config:cfg}).passed);
  assert.ok(compare(scored.records, study, {config:cfg}).passed);
  assert.equal(validateGrader({...config, checks:["schema"]}).passed, false);
  const batch = plan({...config, providers:{default:local, warm:{...local, temperature:0.7}}, concurrency:2});
  assert.equal(batch.calls, 2 * plan(config).calls);
  assert.ok(batch.approval);
}

import {instrument} from "../bindings/npm/index.js";
const numeric = instrument(new Case({id:"numeric", schema:true}));
const body = '{"response_format":{"json_schema":{"schema":{"type":"object","properties":{"10":{},"2":{}}}}}}';
const send = numeric.fetch(async () => new Response(JSON.stringify({
  choices:[{finish_reason:"stop",message:{content:'{"10":1,"2":2}'}}]
})));
await send("fixture", {body});
assert.deepEqual(numeric.finish().inspect().reports[0].trace.orders[""].requested, ["10","2"]);
