# tapelint Rules and Probe Reference

Disclosed reference for [`SKILL.md`](SKILL.md). Consult when resolving a `TL001`-`TL010` diagnostic or triaging a `tapelint probe` failure.

## Static rules (`TL001`-`TL010`)

| Rule | Legacy ID | Severity | Trigger | Fix |
| :--- | :--- | :--- | :--- | :--- |
| `TL001` | `L1_ALPHABETICAL_ORDER` | Error | Multi-field computation/decision object (top-level or nested) sorted alphabetically where outputs precede inputs (`after` before `before`, `result` before `rhs`, `final_answer` before `steps`, `action` before `condition`, `breach_detected` before `threshold`). | Reorder `properties` and `required` (or class/Zod fields) into causal order: index/context -> rule/condition -> inputs/operands -> computed op/delta -> result/verdict. |
| `TL002` | `L1_NESTED_CAUSAL_ORDER` | Error | Non-alphabetical nested object placing a computed output before its input/operand. | Move the input/operand field before the output field inside the nested object. |
| `TL003` | `L1_NESTED_POSTHOC_JUSTIFICATION` | Info | `rule`, `reason`, `rationale`, or `explanation` placed after computed fields inside a nested step. | Move earlier when the justification selects a conditional branch used by the calculation; keep last for unconditional arithmetic. |
| `TL004` | `L1_ORDER_HAZARD` | Warning | Top-level auxiliary reasoning field declared after a target/answer field. | Place derivation/step fields before the target answer field, then validate on the target model. |
| `TL005` | `L2_CONCLUSION_COLLAPSE` | Error | Auxiliary reasoning field typed as a scalar (`int`/`float`/`bool`) or named like a bare conclusion without derivation cues. | Use `str` or `list[str]` (or a causal step object) whose description requires explicit per-step operands. |
| `TL006` | `L3_OPERAND_OMISSION` | Warning | Terse list reasoning field or generic brevity prompt lacking explicit operand names. | Name the exact operands each entry must carry (`before`, `delta`, `after`, `lhs`, `rhs`, or quoted source spans). |
| `TL007` | `L5_UNBOUNDED_LOOP` | Error | Fixpoint wording (`until nothing changes`, `until stable`, `until converged`, `repeat indefinitely`). | Bound iteration explicitly (one entry per input item, or at most `N` passes). |
| `TL008` | `C1_PROMPT_SCHEMA_CONFLICT` | Error | Instructions contradict field descriptions (prose ban vs commentary allowed, `'none'` string vs JSON `null`, evidence-only vs prior knowledge). | Reconcile prompt instructions and schema descriptions into one convention. |
| `TL009` | `C2_HARD_CONSTRAINT_ON_REASONING` | Error | Hard `maxLength`, `minLength`, `pattern`, or `maxItems` on an auxiliary/reasoning field. | Remove hard grammar caps on reasoning fields; keep strict constraints on final target fields only. |
| `TL010` | `D1_DECODER_HAZARD` | Warning | Nesting depth `> 3`, recursive `$ref`, or complex `allOf`/multi-branch unions fragile in XGrammar/Outlines. | Flatten nesting to depth `<= 3` and replace recursive `$ref` / `allOf` merges with explicit flat objects. |

### Business DTO boundary

Plain data-transfer objects (`InvoiceExtraction`, `Address`, `LineItem`, fields ending in `_id`, `_number`, `_date`, `_hours`, `_notes`) are record layouts, not computation tapes. Keep `TL001`-`TL004` scoped to computation/decision objects with causal input/output pairs or step containers; configure project-specific overrides or custom causal pairs in `tapelint.toml`.

## Live probe failure kinds (`tapelint probe`)

Exit code `2` indicates an unhealthy probe or probe execution error. All modes report `max_tokens_exceeded` when usage exceeds the requested completion cap by even one token. This measures reported completion tokens. It does not establish the amount charged. Missing usage is unknown. Use `--emit-scorecard json` or `--emit-scorecard markdown` for a summary grouped by arm and provider.

### Prefix intervention (`--mode prefix-proof`)

Each repetition makes three requests. The ledger stays fixed as property names change across unprefixed, numeric and alphabetic arms. This experiment is excluded from `--mode all`.

- `order_mismatch` indicates a discrepancy in the top-level keys or at least one nested row. `delta_mismatch` indicates a wrong count or value of signed changes. `final_mismatch` indicates an incorrect final balance.
- `transport_error`, `empty_content`, `truncated` and `invalid_json` indicate missing or unusable replies. Inspect the detailed findings before comparing arms.
- `route_status` reports `consistent`, `unverified`, `mixed` or `pin_mismatch`. Only compare providers when attribution is consistent. A single named provider in the request order is checked against the observed provider. Mixed routes and unverified pins fail the comparison.

### Key-order canary (`--mode key-order`)

- `top_level_alphabetical_sort` / `nested_alphabetical_sort`: Response keys arrived in alphabetical order instead of the declared order. Compare the request and response to investigate where order changed.
- `top_level_key_reordered` / `nested_key_reordered`: Wire JSON key order deviated from declared schema order without pure alphabetical sorting.
- `placeholder_fabrication` / `zero_delta_dummy_step`: Model emitted dummy strings (`placeholder`, `noop`, `todo`, `tbd`) or zero-delta no-op rows in an audit step.
- `missing_keys` / `missing_nested_keys`: Required top-level or nested keys omitted from wire JSON.
- `empty_content` / `silent_200_fenced` / `whitespace_loop` / `truncated`: HTTP 200 returned blank content, markdown code fences instead of raw JSON, >200 trailing whitespace chars (FSM stall), or `finish_reason == "length"`.

### Starvation probe (`--mode starvation`)

Compares uncapped shared `max_tokens` (`reasoning.effort = "high"`) against a reserved budget (`reasoning.max_tokens = max_tokens - reserve` and `thinking_token_budget = max_tokens - reserve`).

- `finish_reason_length`: Completion hit token limit before closing the JSON payload.
- `empty_content`: No visible content was returned. Check the finish reason and usage.
- `cap_ignored`: Reported reasoning usage exceeded the configured cap by more than the 32-token tolerance.

### Concurrent load canary (`--mode load`)

- `junk_key`: Degenerate punctuation/empty JSON key (`""`, `"/"`, `"{}"`), indicating guided-decoding FSM corruption under load.
- `whitespace_loop` / `collapsed_output` / `silent_200_fenced` / `invalid_json`: Silent HTTP 200 corruption signatures missed by tiny single-request health checks.
