# Test a provider change on a frozen workload

A warehouse has eight units on hand and three reserved. Your app should receive five available units. A reply of nine, three and six adds up and passes the schema. Shipping six would oversell the item. This is why the `stock` suite checks the source values as well as the calculation.

## Decide what would change your mind

Write down the baseline, candidate, minimal useful gain, unacceptable regressions, primary check and maximum spend before sending a request. Pick an independent unit such as a transaction. Keep all retries and repeats of that transaction together. Reserve fresh cases for confirming any change selected on a pilot.

| Suite | Cases | What to look for |
| --- | ---: | --- |
| `invoices` | 4 | Correct sum from an incorrectly copied tax |
| `inventory` | 4 | Product of two counts, including a zero |
| `support` | 4 | Classification and copied values |
| `stock` | 6 | Available quantity derived before or after its operands |
| `ledger` | 8 | Signed net change, including negatives, equal amounts and zero |

Each suite tests three property orders. These small sets check the evaluation pipeline. They cannot establish a provider ranking. Copy a [suite JSON](../crates/tapelint-eval/suites/) and replace the examples and controls with ones representative of your users. Keep examples with different IDs independent. Store the exact configuration, ordered profiles, evaluator version, date and outputs together privately.

## Check the grader first

```sh
tapelint eval --suite stock --validate-grader
tapelint eval --suite ledger --validate-grader
```

Each gold answer should pass every applicable business rule. Include at least one schema-valid negative that gets the calculation wrong and another that computes correctly from a wrong input. Check `rows` to see which independent check rejects each. Try removing the source check and confirm that validation fails. A successful validation covers only the supplied controls. Test host callbacks separately. See the [Verifiers integration](verifiers.md) to run the two dependent-field tasks in a taskset.

## Separate the comparisons

1. Hold the request, model revision and effort fixed. Change only the endpoint. Capture the actual request, reported model, provider and any differences in serving settings. A different endpoint may use another template or quantization.
2. Within each endpoint, vary one factor such as schema order, reasoning effort or completion limit. Keep the prompt, examples and grading policy fixed. Compare the schema sent with the raw response before an SDK parses or reorders it. A sorted reply alone cannot identify which layer caused it.
3. Repeat at different times and alternate which condition runs first. Account for shared caches and rate limits. A single timeout or partial reply does not establish reasoning exhaustion. Check the finish reason, visible output and available usage counters. Repeat at a higher limit while holding effort fixed.
4. Use [batch preview and recovery](providers.md) to bound calls. Separate missing captures, interrupted calls, explicit failures and successful replies. Never discard an expensive failure or silently replace a failed attempt with a successful retry.

## Report the decision

Report denominators, independent cases, missing pairs, costs, unpriced calls, and acceptance and correctness separately. Include per-case losses even for an overall win. Check the [scope and interval](statistics.md) before attributing a difference. Report selection over multiple routes or weeks separately from a preselected comparison. The per-experiment bounds do not correct a search over an entire dashboard.

A useful result from the [saved invoices](../examples/suites/) is that changing to alphabetical order fixed one invoice and broke another at `/total`. Three of four were right in both orders. The saved examples lack observed requests. They demonstrate the regression check and leave the effect of key order unresolved.

For a shareable reproduction with fictional data, [regenerate the observatory examples](observatory/README.md). Keep operational journals, private input data and original model replies outside the public site.
