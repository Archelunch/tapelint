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
