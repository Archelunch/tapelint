import type { SpawnSyncOptions, SpawnSyncReturns } from "node:child_process";

export interface CheckOptions {
  strict?: boolean;
  fix?: boolean;
  config?: string;
  instructions?: string;
  cwd?: string;
}

export interface LintIssue {
  rule_id: string;
  severity: "error" | "warning" | "info";
  file?: string | null;
  line?: number | null;
  col?: number | null;
  field_path?: string | null;
  message: string;
  suggestion: string;
  penalty: number;
}

export interface CheckResult {
  status: number;
  report: unknown;
  stderr: string;
}

export declare const PLATFORM_PACKAGES: Record<string, string>;

export declare function resolveBinaryPath(): string;

export declare function runTapelint(
  args: string[],
  options?: SpawnSyncOptions
): SpawnSyncReturns<string>;

export declare function check(paths: string[], options?: CheckOptions): CheckResult;

export type Verdict = "pass" | "fail" | "unknown" | "not_applicable";
export type HostCheck = readonly [name:string, version:number, test:(record:string) => boolean];
export interface Report {
  version: 1;
  id: string;
  variant: string;
  replicate: number;
  index: number;
  delivery: Verdict;
  parse: Verdict;
  schema: Verdict;
  target: Verdict;
  full: Verdict;
  application: Verdict;
  application_target: Verdict;
  balance: Verdict;
  order: Verdict;
  trace: {
    first: string | null;
    basis: string;
    missing: string[];
    changes: Record<string, string[]>;
    orders: Record<string, { requested:string[]; observed:string[]; pattern:string }>;
  };
  diagnosis: {
    symptom:string;
    content_state:"unknown"|"absent"|"null"|"refused"|"empty"|"partial"|"text"|"complete";
    possible_exhaustion:boolean;
    visible_bytes:number | null;
    over_limit:boolean | null;
    over_cap:boolean | null;
    over_cap_grace:boolean | null;
    headroom:number | null;
  };
  diff: string[];
  invalid: string[];
  broken: string[];
  reason: string | null;
  checks: Record<string, boolean>;
}
export declare function evaluate(record:Row | DirectInput, checks?:readonly HostCheck[]): Report;

export interface CaseDefinition {
  id: string;
  schema: object | boolean;
  targets?: readonly string[];
  expected?: unknown;
  input_ref?: string;
  balance?: string;
}
export interface Metadata {
  task_key?:string;
  index?: number;
  replicate?: number;
  variant?: string;
  model?: string;
  destination?: string;
  provider?: string;
  requested?: string;
  reported_model?: string;
  backend?: string;
  revision?: string;
  quantization?: string;
  template?: string;
  date?: string;
  setting?: string;
  http?: number;
  transport?: string;
  finish?: string;
  limit?: number;
  cap?: number;
  input_tokens?: number;
  output_tokens?: number;
  reasoning_tokens?: number;
  content_state?: "absent" | "null";
  cost?: number;
  source?: unknown;
  rendered?: unknown;
  request?: unknown;
  application?: unknown;
  key_evidence?: Record<string,{requested:string[];observed:string[]}>;
}
export type DirectInput = Omit<CaseDefinition, "id"> & { response: string; id?: string };
export interface AttemptRecord {
  version: 1;
  case: CaseDefinition;
  attempt: Metadata & {raw?: string | null};
}
export type Row = string | AttemptRecord;
export type Records = Row | Iterable<Row>;
export declare class Case {
  constructor(definition: CaseDefinition);
  definition: CaseDefinition;
  attempt(raw: string | null, metadata?: Metadata): AttemptRecord;
}
export type Metric = "delivery"|"parse"|"schema"|"order"|"full"|"target"|"balance"|"application"|"application_target";
export type CheckName = Metric | `first_${Metric}`;
export type Factor = "backend"|"revision"|"quantization"|"template"|"model"|"provider"|"setting"|"limit"|"cap"|"temperature"|"seed"|"top_p"|"top_k";
type CaseSummary = {
  id: string;
  replicate: number;
  attempts: number[];
  first: Verdict;
  eventual: Verdict;
  missing_first: boolean;
  first_raw_target:Verdict; eventual_raw_target:Verdict; first_raw_full:Verdict; eventual_raw_full:Verdict;
} & Record<`${"first"|"eventual"}_${Exclude<Metric,"full">}`,Verdict>;
export interface Study {
  version: 1;
  summary: Record<string, number>;
  reports: Report[];
  cases: CaseSummary[];
  routes: Array<{route:(string|null)[];attempts:number;cases:number[];root:Record<string,number>;nested:Record<string,number>}>;
  metadata: Record<string, unknown>[];
}
export type Counts = Record<"before"|"after"|"gain"|"loss"|"both_pass"|"both_fail"|"unknown", number>;
export type Regression = {id:string; replicate:number; stage:string; paths:string[]; failed_checks:string[]; phase?:"first"|"last"};
export type Pair = {
  scope:string; losses:Regression[];
  id: string;
  replicate: number;
  status: "matched"|"missing_candidate"|"missing_baseline"|"check_policy"|"route_unverified"|"conditions_changed"|"factor_unverified"|"factor_unchanged";
  paths?: string[];
  order_patterns?: [Record<string,number>,Record<string,number>];
  first_order_patterns?: [Record<string,number>,Record<string,number>];
  first_paths?: string[];
  first_indices?: [number,number];
  last_indices?: [number,number];
  attempts?: [number[],number[]];
  conditions?: [Record<string,unknown>,Record<string,unknown>];
  failed_checks?: CheckName[];
  changed?: string[];
  unrecorded?: string[];
} & Partial<Record<CheckName,"gain"|"loss"|"both_fail"|"both_pass"|"unknown">>;
export type Comparison = Record<CheckName,Counts> & {
  version: 1;
  passed: boolean;
  checks: CheckName[];
  varying: Factor | null;
  matched: number;
  missing: number;
  excluded: number;
  pairs: Pair[];
  scope:string;
};
export type ComparisonOptions = {identity?:boolean; varying?:Factor; checks?:readonly CheckName[]};
export declare function load(path:string):string;
export declare function replay(records:Records):Study;
export declare function replay(records:RunRecords, options:{config:Experiment}):ExperimentReport;
export declare function replay(records:Journal, options:{config:Experiment; providers:Profiles}):BatchReport;
export declare const inspect:typeof replay;
export declare function compare(before:RunRecords, after:RunRecords, options:{config:Experiment}):ReturnType<typeof compareRuns>;
export declare function compare(before:Records, after:Records, options?:ComparisonOptions):Comparison;
export declare function capture(): {
  record(c:Case, raw:string|null, metadata?:Metadata):void;
  inspect():Study;
  save(file:string):void;
};

export interface AuditOptions {
  model: string;
  provider: string;
  provider_name?: string;
  effort?: "default"|"none"|"minimal"|"low"|"medium"|"high"|"xhigh"|"max";
}
export interface AuditTask {
  id: string;
  fields: string[];
  request: Record<string,unknown>;
  schema: object;
  expected: Record<string,number>;
}
export interface AuditPlan extends Required<AuditOptions> {
  version: 1;
  pack: string;
  calls: number;
  tasks: AuditTask[];
}
export interface AuditReport extends Omit<AuditPlan,"tasks"> {
  planned:number;
  sent:number;
  verified:number;
  valid:number;
  correct:number;
  full:number;
  exact:number;
  copied_wrong:number;
  exhausted:number;
  possible_exhaustion:number;
  cost_micros:number;
  unpriced:number;
  stopped:string|null;
  signature:"alphabetical"|"preserved"|"required_order"|"mixed"|"incomplete";
  items:Array<{
    id:string; sent:boolean; verified?:boolean; valid?:boolean; correct?:boolean;
    full?:boolean; inputs?:boolean; consistent?:boolean; copy?:boolean; diff?:string[];
    position?:number; requested?:string[]; required?:string[]; observed?:string[];
    exact?:boolean; alphabetical?:boolean; required_order?:boolean; copied_wrong?:boolean;
    reported_model?:string|null; provider?:string|null; date?:string|null;
    http?:number|null; finish?:string|null; limit?:number|null;
    input_tokens?:number|null; output_tokens?:number|null; reasoning_tokens?:number|null;
    cost_micros?:number|null; unpriced?:boolean; exhausted?:boolean; possible_exhaustion?:boolean;
    diagnosis?:Report["diagnosis"];
  }>;
}
export declare function demo():AuditReport & {synthetic:true; order_only:AuditReport["items"][number]; example:{expected:number[];reply:number[]}};
export declare function audit(options:AuditOptions & {records:Records}):AuditReport;
export declare function audit(options:AuditOptions & {records?:never}):AuditPlan;

export interface Provider {
  kind: "openai" | "anthropic" | "gemini" | "compatible" | "local" | "openrouter";
  model: string;
  base_url?: string;
  auth?: "none";
  expected_model?: string;
  max_tokens?: number;
  temperature?: number;
  effort?: string;
  params?: Partial<Record<"top_p"|"top_k"|"seed"|"frequency_penalty"|"presence_penalty"|"min_p"|"typical_p"|"repetition_penalty", number>>;
  provider?: string;
  provider_name?: string;
  reserve_micros?: number;
  stop_micros?: number;
  price_expires?: number;
}
export type Example = Omit<CaseDefinition, "schema" | "input_ref"> & {
  input?: unknown; prompt?: string; schema?: object | boolean;
};
export type OrderMode = "original" | "reverse" | "alphabetical" | "inputs_first" | "answer_first";
export type SchemaVariant = OrderMode | ({name: string; path?: string} &
  ({order: readonly string[]} | {mode: OrderMode} | {schema: object | boolean}));
export type ScoringRule = Exclude<Metric,"delivery"|"parse"> | ({name: string; path: string} & (
  {op:"present"} | {op:"equals"; value:unknown} | {op:"one_of"; values:readonly unknown[]} |
  {op:"input"|"copy"; from:string} | {op:"range"; min:number; max:number} |
  {op:"sum"|"difference"|"product"; args:readonly [string,string]}
));
export interface Experiment {
  controls?: readonly {id:string; output:unknown; should_pass:boolean}[];
  version?: 1;
  dataset: readonly Example[] | string;
  prompt?: string;
  schema?: object | boolean;
  targets?: readonly string[];
  variants?: readonly SchemaVariant[];
  answer_fields?: readonly string[];
  checks?: readonly ScoringRule[];
  repeats?: number;
  seed?: number;
  policy?: {confidence?:number; min_cases?:number; min_gain?:number};
}
export interface Task {
  slot: number; key: string; id: string; variant: string; replicate: number;
  prompt: string; input: unknown; schema: object | boolean;
}
export type Prediction = AttemptRecord["attempt"];
export type Receipt = Pick<Task,"slot"|"key"> & {attempt: Prediction};
export interface Preview {
  version: 1; calls: number; requests: object[]; destination: string; local: boolean;
  approval: string | null; expires: number; planned_reserve_micros: number | null;
}
export interface Detection {
  local: true; calls: number; sent: number; listed: boolean | null;
  strict_json: boolean; order_preserved: boolean | null; usage: boolean;
  stop: boolean; model_match:boolean | null; stopped: string | null;
  model_list_http: number | null; schema_http: number | null;
}
type Outcomes = {passed:number; failed:number; unknown:number};
type PairedResults = {gain:number; loss:number; unknown:number; both_pass:number; both_fail:number};
export interface ExperimentReport {
  grader_valid:boolean|null;
  version: 1; planned: number; sent: number; passed: boolean; checks: string[]; custom_checks: string[]; policy: Experiment['policy'];
  summary: Array<{acceptance:Outcomes; correctness:Outcomes; variant:string; planned:number; sent:number; usable:number; passed:number;
    failed:number; unknown:number; known_cost:number; unpriced:number}>;
  rows: Array<Pick<Task,"slot"|"id"|"variant"|"replicate"> & {
    accepted:boolean|null; correct:boolean|null; failure?:Regression; correctness_failure?:Regression;
    sent:boolean; passed:boolean|null; usable:boolean; checks?:Record<string,boolean|null>;
    exact_order:boolean|null; cost:number|null; report?:Report;
  }>;
  comparisons: Array<{baseline:string; variant:string; gain:number; loss:number; pairs:number;
    both_pass:number; both_fail:number; unknown:number; cases:number; complete_cases:number;
    delta:number|null; limits:{lower:number; upper:number};
    confidence:{lower:number; upper:number; level:number; method:string; comparisons:number};
    scope:string; losses:Regression[];
    acceptance:PairedResults; correctness:PairedResults & {losses:Regression[]}; correctness_checks:string[];
    evidence:{schema_unobserved:number; schema_mismatch:number; conditions_changed:number;
      prompt_unobserved:number; prompt_mismatch:number; route_unverified:number;
      provider_only:number; matched:number; mixed_routes:boolean};
    recommendation:"prefer_baseline"|"prefer_variant"|"inconclusive"; reason:string}>;
  records?: Receipt[];
  execution?: {sent:number; stopped:string|null};
}
export type Predict = (task: Task) => string | Prediction | Promise<string | Prediction>;
export type RunOptions = Experiment & {
  scorers?: Record<string,(task:Task,attempt:Prediction)=>boolean>;
  keep_records?: boolean;
} & ({predict: Predict} | {records: RunRecords} | {provider: Provider; approve: string});
export declare function suite(name: string): Experiment;
export declare function captureResponse(kind: Provider["kind"] | "responses", body: object | string,
  options?: Pick<Metadata,"request"|"application">): Prediction;
export type RunRecords = readonly Receipt[] | readonly AttemptRecord[] | string;
export type Profiles = Record<string, Provider>;
export type JournalEvent = {version:1; batch:string; profile:string; slot:number; key:string; event:"start"|"finish"; concurrency?:number; seal:string; attempt?:Prediction};
export type Journal = readonly JournalEvent[] | string;
export type BatchOptions = Experiment & {providers:Profiles; concurrency?:number; checkpoint?:Journal; stop_micros?:number};
type Batch = {version:1; batch:string; baseline:string; concurrency:number; stop_micros:number|null; debited_micros:number};
export type BatchPreview = Batch & {calls:number; approval:string|null; expires:number; planned_reserve_micros:number; profiles:Record<string,Omit<Preview,"approval"|"expires"> & {sent:number; interrupted:number; stopped:string|null}>};
export type BatchReport = Batch & {concurrency_history:number[]; passed:boolean; regression_free:boolean; sent:number; interrupted:number;
  cost_micros:number; unpriced:number; stopped:string|null;
  profiles:Record<string,{report:ExperimentReport; sent:number; stopped:string|null; settings:object; destination:string}>;
  comparisons:Record<string,ReturnType<typeof compareRuns>>};
export declare function profileReceipts(journal:Journal, options:{config:Experiment; providers:Profiles; profile:string}):Receipt[];
export declare function validateGrader(config: Experiment):{
  version:1; passed:boolean; gold:number; positive:number; negative:number; issues:string[];
  rows:Array<{id:string; variant:string; kind:"gold"|"positive"|"negative"; expected_pass:boolean;
    observed_pass:boolean|null; schema_valid:boolean; passed:boolean; failed_checks:string[]}>;
};
export declare function toStudy(records:RunRecords, options:{config:Experiment; variant?:string}):AttemptRecord[];
export declare function plan(options: BatchOptions):BatchPreview;
export declare function plan(options: Experiment & {provider:Provider}): Preview;
export declare function plan(options: Experiment): {version:1; calls:number; tasks:Task[]; checks:string[]; variants:string[]; policy:Required<NonNullable<Experiment["policy"]>>};
export declare function detect(provider: Provider, options: {approve:string}): Promise<Detection>;
export declare function detect(provider: Provider): Promise<Preview>;
export declare function run(options:BatchOptions & {approve:string; save?:string}):Promise<BatchReport & {checkpoint:JournalEvent[]}>;
export declare function run(options: RunOptions & {keep_records:true}): Promise<ExperimentReport & {records:Receipt[]}>;
export declare function run(options: RunOptions): Promise<ExperimentReport>;

export declare function compareRuns(config: Experiment, baseline: RunRecords,
  candidate: RunRecords): {
    version: 1; grader_valid:boolean|null; passed: boolean; baseline: ExperimentReport["summary"]; candidate: ExperimentReport["summary"];
    comparisons: Array<ExperimentReport["comparisons"][number] & {schema_variant: string}>;
  };

export { instrument, type Instrument } from './instrument.js';
