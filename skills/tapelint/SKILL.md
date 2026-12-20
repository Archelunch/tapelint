---
name: tapelint
description: Check structured-output schemas for ordering and constraint issues, review suggested edits and diagnose endpoint behavior.
---

1. Run `tapelint check --format json <paths...>` or use the `tapelint_check` MCP tool. Include `--strict` to fail on warnings. Report rule IDs and source locations when available.
2. Consult the [rule reference](RULES.md). Review the dependencies between fields before changing an ordinary record. For supported declarations, use `tapelint check --fix <file>` or the editor code action. Review the diff and rerun the check.
3. Use `tapelint budget --max-tokens <N> --reserve <R>` for a suggested split. Check the finish reason and actual token usage when diagnosing truncation.
4. Run live probes only on an approved endpoint with a request budget. Start with `tapelint probe --base-url <url> --model <id> --mode key-order --reps 2`. Supply credentials by environment variable name with `--api-key-env`. A custom schema is sent to the endpoint. Use `--emit-scorecard markdown` for a summary and `--format json` for detailed findings.
