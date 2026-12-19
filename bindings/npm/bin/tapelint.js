#!/usr/bin/env node
"use strict";

const { spawnSync } = require("node:child_process");
const { resolveBinaryPath } = require("../index.js");

let binaryPath;
try {
  binaryPath = resolveBinaryPath();
} catch (err) {
  process.stderr.write(`${err.message}\n`);
  process.exit(1);
}

const result = spawnSync(binaryPath, process.argv.slice(2), {
  stdio: "inherit",
});

if (result.error) {
  process.stderr.write(`tapelint: failed to execute ${binaryPath}: ${result.error.message}\n`);
  process.exit(1);
}

if (result.signal) {
  process.kill(process.pid, result.signal);
}

process.exit(result.status ?? 1);
