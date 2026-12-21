"use strict";

const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const PLATFORM_PACKAGES = {
  "darwin-arm64": "@tapelint/darwin-arm64",
  "darwin-x64": "@tapelint/darwin-x64",
  "linux-x64": "@tapelint/linux-x64-gnu",
  "linux-arm64": "@tapelint/linux-arm64-gnu",
  "win32-x64": "@tapelint/win32-x64-msvc",
};

function exeName() {
  return process.platform === "win32" ? "tapelint.exe" : "tapelint";
}

function isExecutable(filePath) {
  try {
    fs.accessSync(filePath, fs.constants.X_OK);
    return fs.statSync(filePath).isFile();
  } catch {
    return false;
  }
}

function findOnPath(binName, excludeRealPaths) {
  const pathEnv = process.env.PATH || "";
  const dirs = pathEnv.split(path.delimiter).filter(Boolean);
  for (const dir of dirs) {
    const candidate = path.join(dir, binName);
    if (!isExecutable(candidate)) {
      continue;
    }
    let resolved;
    try {
      resolved = fs.realpathSync(candidate);
    } catch {
      resolved = candidate;
    }
    if (!excludeRealPaths.has(resolved)) {
      return candidate;
    }
  }
  return null;
}

/**
 * Resolve the native `tapelint` binary path.
 * Search order:
 * 1. `TAPELINT_BIN` environment variable
 * 2. Platform-specific optionalDependency package (`@tapelint/<platform>-<arch>`)
 * 3. Monorepo Cargo build output (`../../target/release` or `../../target/debug`)
 * 4. System `PATH` (skipping this Node wrapper script)
 */
function resolveBinaryPath() {
  const bin = exeName();

  if (process.env.TAPELINT_BIN) {
    const envBin = path.resolve(process.env.TAPELINT_BIN);
    if (isExecutable(envBin)) {
      return envBin;
    }
    throw new Error(`tapelint: TAPELINT_BIN is set to "${envBin}" but is not executable.`);
  }

  const key = `${process.platform}-${process.arch}`;
  const pkgName = PLATFORM_PACKAGES[key];
  if (pkgName) {
    try {
      const pkgJson = require.resolve(`${pkgName}/package.json`);
      const pkgBin = path.join(path.dirname(pkgJson), "bin", bin);
      if (isExecutable(pkgBin)) {
        return pkgBin;
      }
    } catch {
      // Optional dependency not installed; continue to fallbacks.
    }
  }

  const repoRoot = path.resolve(__dirname, "..", "..");
  const local = path.join(repoRoot, "bindings", "npm") === __dirname;
  for (const profile of local ? ["release", "debug"] : []) {
    const cargoBin = path.join(repoRoot, "target", profile, bin);
    if (isExecutable(cargoBin)) {
      return cargoBin;
    }
  }

  const selfPaths = new Set();
  for (const p of [path.join(__dirname, "bin", "tapelint.js"), process.argv[1]]) {
    if (p) {
      try {
        selfPaths.add(fs.realpathSync(p));
      } catch {
        // Ignore missing path.
      }
    }
  }

  const pathBin = findOnPath(bin, selfPaths);
  if (pathBin) {
    return pathBin;
  }

  throw new Error(
    `tapelint: could not locate a native binary for ${key}.\n` +
      `Install the platform package or set TAPELINT_BIN to the native executable.`
  );
}

/**
 * Execute `tapelint` synchronously and return the SpawnSyncReturns object.
 */
function runTapelint(args, options = {}) {
  const binaryPath = resolveBinaryPath();
  return spawnSync(binaryPath, args, {
    encoding: "utf8",
    ...options,
  });
}

/**
 * Run `tapelint check --format json` programmatically and return parsed JSON.
 */
function check(paths, options = {}) {
  const args = ["check", "--format", "json"];
  if (options.strict) args.push("--strict");
  if (options.fix) args.push("--fix");
  if (options.config) args.push("--config", options.config);
  if (options.instructions) args.push("--instructions", options.instructions);
  args.push("--", ...paths);

  const res = runTapelint(args, { cwd: options.cwd });
  if (res.error) {
    throw res.error;
  }
  const stdout = (res.stdout || "").trim();
  const parsed = stdout ? JSON.parse(stdout) : null;
  return {
    status: res.status ?? 1,
    report: parsed,
    stderr: res.stderr || "",
  };
}

module.exports = {
  PLATFORM_PACKAGES,
  resolveBinaryPath,
  runTapelint,
  check,
};

/** Use ordered JSON text to avoid key reordering and Number coercion. */
function evaluate(record, checks = []) {
  if (record && Object.hasOwn(record, "response")) {
    const { response, ...fields } = record;
    if (typeof response !== "string") throw new TypeError("response must be original text");
    record = new Case({ id: "reply", ...fields }).attempt(response);
  }
  record = line(record);
  const report = decode(nativeModule().evaluateJson(record));
  for (const [name, version, check] of checks) {
    const key = name + "@" + version;
    if (typeof name !== "string" || !/^[A-Za-z0-9._-]+$/.test(name) ||
        !Number.isInteger(version) || version < 1 || version > 4294967295 ||
        Object.hasOwn(report.checks, key)) throw new Error("invalid or duplicate check");
    const passed = check(record);
    if (typeof passed !== "boolean") throw new TypeError("expected boolean verdict");
    report.checks[key] = passed;
  }
  return report;
}
module.exports.evaluate = evaluate;


function nativeModule() {
  const local = path.join(__dirname, "tapelint.node");
  const platform = PLATFORM_PACKAGES[process.platform + "-" + process.arch];
  if (fs.existsSync(local)) return require(local);
  if (!platform) throw new Error("unsupported native platform");
  return require(platform + "/bin/tapelint.node");
}

function decode(text) {
  return JSON.parse(text, (_, value) => {
    if (Number.isInteger(value) && !Number.isSafeInteger(value)) {
      throw new RangeError("report contains an unsafe integer");
    }
    return value;
  });
}

function encode(value) {
  return JSON.stringify(value, (_, v) => {
    if (typeof v === "number" && (!Number.isFinite(v) ||
        (Number.isInteger(v) && !Number.isSafeInteger(v)))) {
      throw new RangeError("unsafe numeric input, pass original JSON text");
    }
    return v;
  });
}

function line(record) {
  if (record && typeof record === "object" && !Array.isArray(record)) return encode(record);
  if (typeof record !== "string" || !record.trimStart().startsWith("{")) {
    throw new TypeError("expected a record or JSON object text. Use load(path) to read a file");
  }
  return record;
}

function text(records) {
  if (typeof records === "string" || !records?.[Symbol.iterator]) return line(records);
  const rows = [];
  let size = 0;
  for (const row of records) {
    const value = line(row);
    size += Buffer.byteLength(value) + 1;
    if (size > 128 * 1024 * 1024 || rows.length >= 50000) throw new RangeError("split the study into smaller files");
    rows.push(value);
  }
  return rows.join("\n");
}

class Case {
  constructor(definition) {
    this.definition = definition;
  }
  attempt(raw, metadata = {}) {
    if (raw != null && typeof raw !== "string") throw new TypeError("raw must be original reply text");
    return { version: 1, case: this.definition, attempt: { ...metadata, raw } };
  }
}
module.exports.Case = Case;

module.exports.load = function load(file) {
  if (fs.statSync(file).size > 128 * 1024 * 1024) throw new RangeError("split the study into smaller files");
  return new TextDecoder("utf-8", {fatal: true}).decode(fs.readFileSync(file));
};

function replay(records, {config, providers} = {}) {
  if (providers !== undefined) {
    if (!config) throw new TypeError("journal replay requires config");
    return experiment("batch", {config, providers, checkpoint: receipts(records), offline:true});
  }
  if (config !== undefined) return experiment("score", {config, records: receipts(records)});
  return decode(nativeModule().studyJson(text(records), null, "{}"));
}
module.exports.replay = replay;
module.exports.inspect = replay;

module.exports.compare = function compare(before, after, options = {}) {
  if (options.config !== undefined) {
    if (Object.keys(options).length !== 1) throw new TypeError("experiment comparison uses the frozen design");
    return module.exports.compareRuns(options.config, before, after);
  }
  if (options.checks !== undefined && (!Array.isArray(options.checks) || !options.checks.length)) {
    throw new TypeError("choose at least one check or omit checks");
  }
  return decode(nativeModule().studyJson(text(before), text(after), encode(options)));
};

module.exports.capture = function capture() {
  const rows = [];
  return {
    record(c, raw, metadata, request) {
      const record = c.attempt(raw, metadata);
      rows.push(request === undefined ? line(record) : experiment("wire_row", {record, request}));
    },
    inspect() { return replay(rows); },
    save(file) { replay(rows); fs.writeFileSync(file, text(rows) + "\n", { flag: "wx", mode: 0o600 }); }
  };
};

module.exports.demo = function demo() {
  return decode(nativeModule().auditJson("null", null));
};

module.exports.audit = function audit({model, provider, provider_name = provider, effort = "default", records, ...extra}) {
  if (Object.keys(extra).length) throw new TypeError("unknown audit option");
  const config = encode({ model, provider, provider_name, effort });
  return decode(nativeModule().auditJson(config, records === undefined ? null : text(records)));
};

function experiment(op, args) {
  return decode(nativeModule().experimentJson(encode({op, ...args})));
}

async function dispatch(op, args) {
  return decode(await nativeModule().dispatchJson(encode({op, ...args})));
}

module.exports.suite = function suite(name) {
  return experiment("suite", {name});
};

module.exports.captureResponse = function captureResponse(kind, body, {request, application} = {}) {
  const attempt = experiment("capture", {kind, request, body: typeof body === "string" ? body : encode(body)});
  if (application !== undefined) attempt.application = application;
  return attempt;
};

module.exports.profileReceipts = (journal, {config, providers, profile}) => {
  if (typeof profile !== "string") throw new TypeError("expected a profile name");
  return experiment("batch", {config, providers, checkpoint:receipts(journal), offline:true, profile});
};

module.exports.validateGrader = config => experiment("validate", {config});
module.exports.toStudy = (records, {config, variant}) =>
  experiment("study_records", {config, variant, records: receipts(records)});

function plan({provider, providers, concurrency, checkpoint, stop_micros, ...config}) {
  if (providers !== undefined) {
    if (provider !== undefined) throw new TypeError("choose provider or providers");
    return experiment("batch", {config, providers, concurrency, stop_micros,
      checkpoint: checkpoint === undefined ? [] : receipts(checkpoint)});
  }
  if ([checkpoint, concurrency, stop_micros].some(x => x !== undefined)) {
    throw new TypeError("batch settings require providers");
  }
  return experiment(provider === undefined ? "plan" : "provider", {config, provider});
}
module.exports.plan = plan;

module.exports.detect = async function detect(provider, {approve} = {}) {
  return dispatch("detect", {provider, approve});
};

module.exports.run = async function run({
  predict, records, provider, approve, scorers, keep_records = false,
  providers, concurrency, checkpoint, stop_micros, save, ...options
}) {
  if ([predict, records, provider, providers].filter(x => x !== undefined).length !== 1) {
    throw new TypeError("choose exactly one of predict, records, provider or providers");
  }
  if (providers !== undefined) {
    if (typeof approve !== "string" || scorers || keep_records) {
      throw new TypeError("batches require approval, declarative checks and return a checkpoint");
    }
    return dispatch("batch", {config: options, providers, stop_micros, concurrency, approve, save,
      checkpoint: checkpoint === undefined ? [] : receipts(checkpoint)});
  }
  if ([checkpoint, concurrency, stop_micros, save].some(x => x !== undefined)) {
    throw new TypeError("batch settings require providers");
  }
  if ((provider === undefined) !== (approve === undefined)) {
    throw new TypeError("provider execution requires approval from plan");
  }
  // Snapshot before awaiting user code so in-flight edits cannot move the target.
  const config = decode(encode(options));
  const tasks = predict !== undefined || scorers ? plan(config).tasks : [];
  let execution;
  if (predict !== undefined) {
    records = [];
    for (const task of tasks) {
      const prediction = await predict(decode(encode(task)));
      const attempt = typeof prediction === "string" ? {raw: prediction} : prediction;
      records.push({slot: task.slot, key: task.key, attempt: decode(encode(attempt))});
    }
  } else if (provider !== undefined) {
    const result = await dispatch("provider", {config, provider, approve});
    ({receipts: records, ...execution} = result);
  } else {
    records = receipts(records);
    if (scorers || keep_records) records = experiment("normalize", {config, records});
  }
  let grades;
  if (scorers) {
    const byKey = new Map(tasks.map(task => [task.key, task]));
    grades = {};
    for (const {key, attempt} of records) {
      if (!byKey.has(key)) throw new Error("mismatched receipt");
      grades[key] = Object.fromEntries(Object.entries(scorers).map(([name, fn]) => {
        const result = fn(decode(encode(byKey.get(key))), decode(encode(attempt)));
        if (typeof result !== "boolean") throw new TypeError("scorers must return boolean");
        return [name, result];
      }));
    }
  }
  const report = experiment("score", {config, records, grades});
  if (execution) report.execution = execution;
  if (keep_records) report.records = records;
  return report;
};

function receipts(records) {
  return typeof records === "string" ? records : decode(encode(records));
}

module.exports.compareRuns = function compareRuns(config, baseline, candidate) {
  return experiment("compare_runs", {config, baseline: receipts(baseline), candidate: receipts(candidate)});
};

const {instrument} = require("./instrument.js");
module.exports.instrument = (task, options) => instrument(task, options, text => experiment("wire_request", {text}));
