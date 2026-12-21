# Audit one structured-output route

For measured examples, see the [December 2026 OpenRouter investigation](provider-audit/README.md). The CLI runs the eight ordering controls on a route you choose. The investigation also includes separate task, framework and tool experiments.

Run `tapelint audit --demo` offline. The two counters must end at 36 and 51. A response of 25, 10, 15 and 15 passes schema validation, subtraction and copying. Both inputs are wrong. A second example gets every value right in another order.

## What one run measures

`dependencies@1` uses eight strict-schema requests. The first six use two known numbers, a signed difference and a copy. They move the answer between third and last, repeat those requests, use alphabetical properties and change the required list in isolation. The final pair uses renamed keys, independent bounded counter updates, and answer third or first. Each expected value is computed locally. Only `request` goes to the model.

For each reply, inspect the requested properties, required list, observed keys, source values (`inputs`), recomputation (`consistent`), repetition (`copy`), reference result (`correct`) and entire reference (`full`). `copied_wrong` counts wrong results that pass recomputation and copying. A correct result can also conceal two input errors that cancel. Exhaustion counts include verified replies only. Individual diagnoses remain visible for unmatched receipts. All metrics describe these specific tasks.

`verified` requires HTTP 200, the requested model ID in the response and, for a hosted route, the expected provider display name. It checks reported identity only. A tag may match multiple deployments. A usable reply also needs a normal stop, successful delivery, duplicate-free JSON and a passing schema. Results with fewer than eight usable replies have an `incomplete` signature. A complete signature describes either the properties order, alphabetical order, required order or a mixed pattern across all eight. The response cannot identify which internal component changed the order.

## Preview or execute

The default CLI action prints the plan without making requests. This local example requires a numeric loopback URL and a server reporting the requested model name.

```sh
tapelint audit --model local-test --provider local --base-url http://127.0.0.1:8000/v1
```

For a hosted plan use an [OpenRouter provider tag](https://openrouter.ai/docs/guides/routing/provider-selection) and the provider display name. The following values are fictional. A plan without prices cannot run.

```sh
tapelint audit --model example/model --provider example/fast --provider-name Example --effort low
```

1. Check model support, route, schema, prompts and requested token limits in the preview. Omit effort for the default. For paid runs, supply `--reserve-micros` per call, `--stop-micros` for the dispatch threshold and `--price-expires` as a future Unix timestamp. One million units equal one US dollar. Budget for input, completion, reasoning and request fees. Review `planned_reserve_micros` and `calls`.
2. Use a dedicated spending-limited `OPENROUTER_API_KEY` only for approved hosted execution. Repeat the same command with `--approve TOKEN --save receipts.jsonl` using the returned approval within ten minutes. Choose a new file. It contains raw replies and synthetic requests. Keep it private. Local dispatch never sends a hosted key.
3. Calls are sequential. The hosted request restricts provider selection, disables fallback and requests supported parameters. Missing prices, reserve overruns, route mismatches or delivery failures stop further dispatch. Providers can exceed requested limits. Inspect `stopped`, `sent`, `unpriced` and `cost_micros` even when the CLI returns zero. A stopped report is still a report. Invalid commands return 2.
4. To test timing effects, plan another run with `--reverse` and review it separately. Keep the settings fixed. Use repeated, counterbalanced trials and representative cases before changing a production schema. Eight related examples cannot establish a general performance difference.

Recheck the saved file offline with the same identity and effort, omitting the URL, approval and price flags.

```sh
tapelint audit --model local-test --provider local --records receipts.jsonl --format json
```

## Use a native library

In Python call `tapelint.audit(model="local-test", provider="local")`. In JS or TS call `audit({model:"local-test", provider:"local"})`. In Rust use `Audit::new("local-test", "local", "local", "default")?.plan()`. These calls build a plan offline. Use your own transport for application-specific authentication, scheduling and cancellation. Send only the request object. Record the exact request you sent. A serializer that changes property order invalidates this control.

Pass saved JSONL as `records` alongside the same options, or use `Audit::score` in Rust. Pass `provider_name` separately if the display name differs from the tag. Each line needs a version 1 case with the task's `id`, `schema` and `expected` plus an attempt with `request`, `requested` (tag), `reported_model`, `provider`, `http`, `finish` and `raw`. Include token counts, cost and capture date where available. CLI captures use Unix seconds as a string. Keep dispatch order intact. Supply only first attempts with index zero. Omit unsent tasks. Use ordinary replay to analyze retries. The scorer rejects duplicate tasks and altered requests. A missing task stays visible. Use [ordinary replay](first-run.md) for different tasks, altered prompts or missing request bodies.

## Investigate a length stop

A reasoning-heavy stop with an explicitly empty answer is stronger evidence than missing text. Check [the capture fields](evaluation.md#diagnose-a-local-endpoint). Verify the output channel and inspect refusal or transport status before changing limits. Repeat with a larger total limit only. Then return to the original limit and change effort only. Check success, token counts, and known costs on the same cases. A requested effort alone cannot prove that the endpoint applied it.

For repeated monitoring use [the watchlist](scorecard.md). For control design, missing-data handling and reporting see [the audit skill](../skills/tapelint-audit/SKILL.md).
