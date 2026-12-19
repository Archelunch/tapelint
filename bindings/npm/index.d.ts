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
