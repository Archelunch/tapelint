# tapelint Rules and Probe Reference

All built-in lint findings are advisory by default. An explicit project rule can promote a finding to an error. Override them in `tapelint.toml` by rule code or legacy ID.

## Static rules (`TL001`-`TL010`)

Order checks infer possible dependencies from names, roles and configured pairs. A warning cannot establish the order a model saw, or whether a different order improves accuracy. A warning alone passes `tapelint check` and fails `tapelint check --strict`.

Test one change in a copy. Keep prompts, cases, provider, model and token budget fixed. Check the serialized request and raw reply before any parsing or repair. Compare correctness on all matched cases, including failed attempts. A change in output order alone is insufficient reason to adopt an edit.

`check --fix` writes files in place. For JSON Schema it can reorder both `properties` and the `required` list. Review the diff. To isolate the effect of property order, keep the `required` list identical across both variants.

| Rule | Legacy ID | Severity | Trigger | Suggested check or change |
| :--- | :--- | :--- | :--- | :--- |
| `TL001` | `L1_ALPHABETICAL_ORDER` | Warning | Alphabetical fields place a likely output before supporting fields, such as `after` before `before` or `final_answer` before `steps`. | If those fields are dependencies, test a copy with the inputs first. |
| `TL002` | `L1_NESTED_CAUSAL_ORDER` | Warning | A non-alphabetical nested object places a likely output before an input. | Try moving the input before the output in the nested object. |
| `TL003` | `L1_NESTED_POSTHOC_JUSTIFICATION` | Info | A nested rule or explanation follows a computed field. | Test moving it earlier only if it selects a branch used in the calculation. |
| `TL004` | `L1_ORDER_HAZARD` | Warning | A top-level supporting field follows the answer. | If the reply follows declaration order, try supporting fields first. |
| `TL005` | `L2_CONCLUSION_COLLAPSE` | Warning | Auxiliary reasoning field typed as a scalar (`int`/`float`/`bool`) or named like a bare conclusion without derivation cues. | Use `str` or `list[str]` (or a causal step object) whose description requires explicit per-step operands. |
| `TL006` | `L3_OPERAND_OMISSION` | Warning | A standalone `list[int]` without derivation cues is exempt from TL005 and TL006. Terse list reasoning field or generic brevity prompt lacking explicit operand names. | Name the exact operands each entry must carry (`before`, `delta`, `after`, `lhs`, `rhs`, or quoted source spans). |
| `TL007` | `L5_UNBOUNDED_LOOP` | Warning | Fixpoint wording (`until nothing changes`, `until stable`, `until converged`, `repeat indefinitely`). Recognized bounds include “up to 3 iterations”, “at most 2 passes”, “limit of 4 steps” and “stop after 1 round”. | Bound iteration explicitly (one entry per input item, or at most `N` passes). |
| `TL008` | `C1_PROMPT_SCHEMA_CONFLICT` | Warning | Instructions may contradict field descriptions (prose ban vs commentary allowed, `'none'` string vs JSON `null`, evidence-only vs prior knowledge). An explicit ban on prior knowledge does not count as requesting it. | Reconcile prompt instructions and schema descriptions into one convention. |
| `TL009` | `C2_HARD_CONSTRAINT_ON_REASONING` | Warning | Hard `maxLength`, `minLength`, `pattern`, or `maxItems` on an auxiliary/reasoning field. | Keep required constraints. Test optional limits separately and compare delivery and accuracy. |
| `TL010` | `D1_DECODER_HAZARD` | Warning | Nesting depth `> 3`, recursive `$ref`, or multi-branch schemas that may be difficult for constrained decoders. | Measure acceptance and latency on the target decoder before trying a flatter schema. |

### Business DTO boundary

Alphabetical order alone does not trigger TL001. For example, an address can list `city`, `country`, `postal_code` and `street` in that order. Use custom causal pairs for domain-specific dependencies.

## Live probe failure kinds (`tapelint probe`)

Exit code `2` indicates an unhealthy probe or probe execution error. All modes report `max_tokens_exceeded` when usage exceeds the requested completion cap by even one token. This measures reported completion tokens. It does not establish the amount charged. Missing usage is unknown. Use `--emit-scorecard json` or `--emit-scorecard markdown` for a summary grouped by arm and provider.

### Prefix intervention (`--mode prefix-proof`)

Each repetition makes three requests. The ledger stays fixed as property names change across unprefixed, numeric and alphabetic arms. This comparison is excluded from `--mode all`.

- `order_mismatch` indicates a discrepancy in the top-level keys or at least one nested row. `delta_mismatch` indicates a wrong count or value of signed changes. `final_mismatch` indicates an incorrect final balance.
- `transport_error`, `empty_content`, `truncated` and `invalid_json` indicate missing or unusable replies. Inspect the detailed findings before comparing arms.
- `route_status` reports `consistent`, `unverified`, `mixed` or `pin_mismatch`. Only compare providers when attribution is consistent. A single named provider in the request order is checked against the observed provider. Mixed routes and unverified pins fail the comparison.

### Key-order canary (`--mode key-order`)

- `top_level_alphabetical_sort` / `nested_alphabetical_sort`: Response keys arrived alphabetically despite a different declaration. Confirm with a second permutation and renamed keys. The observation alone cannot identify which layer caused it.
- `top_level_key_reordered` / `nested_key_reordered`: Wire JSON key order deviated from declared schema order without pure alphabetical sorting.
- `placeholder_fabrication` / `zero_delta_dummy_step`: Response contains dummy strings (`placeholder`, `noop`, `todo`, `tbd`) or zero-delta no-op rows in the built-in nonzero canary. A custom schema can legitimately contain zero changes.
- `missing_keys` / `missing_nested_keys`: Required top-level or nested keys omitted from wire JSON.
- `empty_content` / `silent_200_fenced` / `whitespace_loop` / `truncated`: HTTP 200 returned blank content, markdown code fences instead of raw JSON, >200 trailing whitespace chars, or `finish_reason == "length"`.

### Starvation probe (`--mode starvation`)

Compares shared `max_tokens` (`reasoning.effort = "high"`) against a reserved budget (`reasoning.max_tokens = max_tokens - reserve` and `thinking_token_budget = max_tokens - reserve`).

- `finish_reason_length`: The service reported a length stop. Check the actual content and token counts separately.
- `empty_content`: The probe received an empty or whitespace-only string.
- `missing_content`: The content field was absent or null. A length stop and high reported reasoning usage support only a possible budget explanation when no string was captured.
- `cap_ignored`: Reported reasoning usage exceeded the configured cap by more than the 32-token tolerance.

### Concurrent load canary (`--mode load`)

- `junk_key`: Degenerate punctuation/empty JSON key (`""`, `"/"`, `"{}"`), observed under load.
- `whitespace_loop` / `collapsed_output` / `silent_200_fenced` / `invalid_json`: The probe found a suspicious response shape. Compare with a single-request baseline before attributing it to concurrency.
