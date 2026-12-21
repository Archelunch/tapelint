# Should I change my schema?

Suppose a candidate fixes ten refunds and breaks two that previously worked. Across 100 independent refund cases with one paired attempt each, that is an observed gain of eight percentage points. The other 88 pairs still matter. Inspect the two regressions, the number of complete cases and the uncertainty interval before adopting the change.

This page describes comparisons within an experiment. For saved runs and retry regressions, see [replay and comparison](evaluation.md).

## Choose what counts as a win

The first variant is the baseline. Each alternative is compared with that baseline on the same case IDs and replicate numbers. Choose the checks before looking at replies. Suppose all 40 replies are `{}`. Replacing a schema that requires `total` with one that accepts any object gives 40 gains in acceptance. Nothing changed in the replies. A recommendation needs evidence that more answers meet a fixed correctness check.

Each comparison reports three outcomes.

| Outcome | What counts as a pass |
| --- | --- |
| Outer `gain`, `loss`, `delta`, `confidence` and related fields | Successful delivery, schema validity and every selected check, including host checks when supplied. The regression gate also checks for independent correctness losses. |
| `acceptance` | Successful delivery and validation against the assigned variant's schema. |
| `correctness` | Successful delivery, parsed JSON and the independent checks listed in `correctness_checks`. **Only this outcome drives a directional recommendation.** |

The independent checks are `full`, `target`, `application`, `application_target`, and the `input` and `equals` operations. They compare against a reference, source field or fixed literal. A schema-invalid reply can have a correct target. Missing references leave correctness unknown. A delivery or parse failure counts against correctness when the reference is available. With no independent check, even a perfectly consistent calculation provides no correctness verdict. A literal or source check establishes only what it tests. A model may copy an invoice number correctly while getting the amount wrong.

Each row exposes `accepted`, `correct` and `passed` as true, false or null. The legacy `usable` flag is true only for a known acceptance. A missing reply capture without explicit failure evidence is unknown, even if the application value matches the reference. The application check itself remains visible. A captured empty response or a confirmed missing content field counts as a failure. Per-variant summaries include `acceptance` and `correctness` counts. Inspect `losses` and `correctness.losses` for case IDs, replicate numbers, observed stages, paths and failed checks. A stage identifies where the evaluator observed a problem. The cause can be earlier. A strict no-regression check and an aggregate preference answer different questions. Inspect both before adopting a change.

Set the experiment's top-level `policy` field to override the defaults below. All three settings are optional.

```json
{"policy": {"confidence": 0.95, "min_cases": 20, "min_gain": 0.02}}
```

- `confidence` is the simultaneous confidence level for all comparisons in this experiment. Use a fraction strictly between zero and one.
- `min_cases` is a positive integer. It sets the minimum number of cases with every paired replicate observed. This floor alone cannot guarantee enough precision.
- `min_gain` is the smallest improvement worth acting on, as an absolute pass-rate difference between zero and one. The default means two percentage points.

## Read the report

Each entry in `comparisons` covers one candidate. With only a baseline the list is empty. The counts and interval fields below repeat inside `acceptance` and `correctness`. Read `correctness.confidence` when interpreting a recommendation. The family correction covers alternatives within an outcome. It does not cover selecting the most favorable outcome after the run.

| Fields | Interpretation |
| --- | --- |
| `baseline`, `variant` | The two configurations being compared. |
| `pairs`, `gain`, `loss` | Scheduled pairs, pairs where only the candidate passed, and pairs where only the baseline passed. |
| `both_pass`, `both_fail`, `unknown` | The remaining pairs. An unsent request or an unavailable verdict leaves the pair unresolved. Failed delivery or schema validation fails the combined verdict. |
| `cases`, `complete_cases` | Distinct case IDs and the subset with known results for all paired replicates. |
| `delta` | Candidate pass rate minus baseline pass rate. Average paired differences within each case first, then weight cases equally. This is `null` when any pair is unresolved or there are no cases. |
| `limits.lower`, `limits.upper` | Smallest and largest observed differences compatible with the missing verdicts. Keep each known result fixed. With complete data both endpoints equal `delta`. |
| `confidence.lower`, `confidence.upper` | The uncertainty interval for the expected paired difference. It includes uncertainty from missing verdicts and case sampling. |
| `confidence.level`, `confidence.comparisons`, `confidence.method` | The chosen family confidence level, number of baseline comparisons and interval method. |

A known baseline pass paired with a missing candidate contributes between −1 and 0. A missing baseline paired with a candidate pass contributes between 0 and +1. Two missing verdicts contribute between −1 and +1. This keeps missing requests visible even when they cluster on difficult cases.

Once the complete-case minimum for correctness is met, `prefer_variant` requires the lower confidence bound to exceed `min_gain`. Similarly, `prefer_baseline` requires the upper bound to be below the negative margin. Otherwise the result is `inconclusive`. That result leaves open the possibility of a meaningful difference. The accompanying `reason` explains the decision.

For one candidate with the defaults, 40 gains on 40 distinct complete cases yield an interval of approximately [0.746, 1.000]. Forty gains on 40 repeats of **one** case yield approximately [−0.983, 1.000] and an inconclusive result. More repeats explore variability on that case. More independent cases help establish whether the change transfers.

If both variants produce the same serialized schema for every scheduled case and replicate, the recommendation stays `inconclusive` with reason `identical_schemas`. For example, alphabetizing a schema whose fields are already alphabetical leaves it unchanged. Differences between replies can still occur. Counts and intervals remain available to inspect that variability. The comparison preserves member order, including in nested objects.

## Limits on the conclusion

The recommendation covers only the listed independent checks. Review cost, latency, usability and individual failures separately. An order check affects the combined verdict. Order alone cannot justify a correctness recommendation. If a new schema changes both names and order, the comparison measures their joint effect.

Use representative independent case IDs. Keep near duplicates together. Replaying one cached answer under many IDs, or sharing a failing backend across cases, can overstate precision. Balance dispatch order, record the actual route, and hold other settings fixed when testing one change. Confirm promising changes on fresh cases. Repeating a search across datasets, providers or weeks and reporting only the best result falls outside this correction.

## How the interval is computed

`bounded_betting_bonferroni` uses a fixed mixture of bounded-mean tests based on [Waudby-Smith and Ramdas](https://arxiv.org/abs/2010.09686). It uses no normal approximation. Fix the case sample, replicate schedule, checks and variants before comparing results.

For each case, let `x` be its average paired difference, in [−1, 1]. For a proposed mean `m` between −1 and 1, multiply `1 + b × (x − m) / (1 + m)` across cases for each fixed `b` in {1, 0.75, 0.5, 0.25, 0.125, 0.05, 0.01, 0.001}. Average those eight products. Under independent cases with average expected score at most `m`, each product has expectation at most one. This follows by independence and the arithmetic–geometric mean inequality for the nonnegative factors.

For `K` alternatives, the one-sided error allowance is `(1 − confidence) / (2 × K)`. Markov's inequality bounds the chance that the average product reaches the reciprocal of that allowance. Bisection finds the lower endpoint using the worst compatible scores. Repeat with the signs reversed for the upper endpoint. Bonferroni allocation covers both directions and all declared alternatives even when they share a baseline. Conservative intervals are possible, especially with small samples.

## Check the recorded conditions

The experiment compares the captured request schema with the assigned schema, including property order. It also compares the prompt against the assigned text. It recognizes plain `input` or `prompt`, a final user message in `messages` or `input`, and a final user turn in `contents`. A single text block is supported. Extra templates or multipart content may need an application-specific review. Each arm needs a recorded model, reported model and a destination or observed provider. Routed requests need an observed provider. Shared missing fields cannot demonstrate that a hidden setting matched.

Inspect `evidence.schema_unobserved`, `schema_mismatch`, `prompt_unobserved`, `prompt_mismatch`, `route_unverified` and `mixed_routes`. The first five count affected receipts. The last flags a mixture of recorded routes within an arm. `matched` counts pairs with both receipts. `conditions_changed` compares captured request bodies after removing the measured schema and also checks recorded model, endpoint, provider and decoding metadata. Sampling changes such as `min_p` matter.

| Comparison scope | Interpretation |
| --- | --- |
| `schema` | Within one experiment, recorded conditions match apart from the assigned schemas. Identical schemas suppress a recommendation. |
| `provider` | Across two runs, every matched pair changed observed provider. The remaining request and recorded settings agree after removing provider selector labels. This identifies a recorded provider contrast. It cannot verify internal serving conditions. |
| `whole_run` | The two captured configurations differ beyond an isolated provider change, for example in model or sampling settings. A preference covers the entire change. |
| `same_configuration` | The same recorded settings were repeated. The comparison describes variability and cannot support a switch. |
| `unverified` | Missing, mismatched, mixed or confounded evidence prevents a recommendation. Descriptive counts remain available. |

When comparing two sets of receipts under one frozen design, each schema forms its own paired comparison. The correction covers the number of schemas. The regression gate fails on a combined loss, an unknown combined pair or a separate correctness loss, even when the confidence bounds remain wide. Suppose both replies omit the required field `y`. The first returns `{"x":1}` with the expected value of `x`. The second returns `{"x":0}`. Both fail the schema, but a target check on `/x` records a correctness loss at `/x`. The combined loss count stays zero. Inspect `correctness.losses` for the value change and the individual reports for structural failures. A passing regression check alone cannot demonstrate a controlled comparison.

For saved records, `Study::compare_with` exposes `scope` on the comparison and each pair. With `varying: "provider"`, observed provider names alone can produce a descriptive match. The pair stays `unverified` without a recognized nonempty prompt, model evidence and a captured schema matching the case, including member order. Removing provider selectors preserves the order of the remaining request fields. A mixture of recorded routes within a run sets `mixed_routes` and fails the provider regression gate. The `destination` field in Study metadata is a fingerprint to avoid including a URL in reports. Use the retained requests to inspect original routing details.

In `Study::replay`, compare `first_raw_target` and `eventual_raw_target` with `first_target` and `eventual_target`. The raw fields show the reference verdict on the parsed reply before applying delivery and schema requirements. `first_raw_full` and `eventual_raw_full` show the same distinction for the complete reply. These fields describe attempts, including retries. Use the experiment comparison for the separate correctness regression gate.

## Test the grader offline

First supply `expected` for each labeled dataset row. To challenge the grader, add a top-level `controls` array to an experiment. Each control uses an existing case ID. For this example the case `bill-1` has a reference of `{"total":1285,"currency":"USD"}` and both fields are required.

```json
{
  "checks": ["full"],
  "controls": [
    {"id":"bill-1","output":{"total":1280,"currency":"USD"},"should_pass":false},
    {"id":"bill-1","output":{"total":1285,"currency":"EUR"},"should_pass":false}
  ]
}
```

`Experiment::validate_grader()` runs every reference as a positive gold control and every supplied output once per variant. Set `should_pass` to true for additional accepted answers. It uses the supplied output as both raw and application data. Positive controls must also pass the declared business rules. Property order is omitted because it varies across variants. Negative controls must fail an independent correctness check. The grader invokes no predictors, application transformations or host scorers. Neither controls nor references enter the prediction task.

A passing validation needs an independent check, at least one positive and one negative, and the intended verdict for every control. Even a negative must satisfy the schema so a structural rejection cannot masquerade as detection of a wrong value. Review `rows` for unexpected passes, unknown outcomes and schema failures. Counts include each tested variant. A failing nonempty control set sets `grader_valid` to false and prevents directional recommendations. Without manual controls `grader_valid` is null. Test discriminating examples for each consequential error mode and keep a separate set of fresh cases for confirmation.
