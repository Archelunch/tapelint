# Weekly provider checks

The monitor tests the model, endpoint tag and effort combinations in your watchlist. It does not discover new endpoints. For a dated survey of 253 active routes, read the [December 2026 OpenRouter investigation](provider-audit/README.md).

Open [the observatory](observatory/index.html) from a local checkout. It runs offline and shows clearly labeled examples until you add a measured snapshot. Select a week, filter by model, provider, effort or order and choose a square to inspect the counts. The [Markdown scorecard](PROVIDER_SCORECARD.md) lists the latest snapshot when available.

## Preview a watchlist for free

Save a configuration like this as `monitor.json` outside the checkout. These identifiers and prices are fictional. Replace them with public model IDs, [OpenRouter routing tags](https://openrouter.ai/docs/guides/routing/provider-selection), exact expected provider names from responses, supported effort levels and conservatively estimated prices before any paid run.

```json
{
  "stop_micros": 5000000,
  "price_until": "2026-01-31",
  "routes": [
    {
      "model": "example/atlas",
      "provider": "east/fast",
      "expected_provider": "Example East",
      "efforts": ["default", "low"],
      "reserve_micros": 10000
    },
    {
      "model": "example/atlas",
      "provider": "north",
      "expected_provider": "Example North",
      "efforts": ["default"],
      "reserve_micros": 12000
    }
  ]
}
```

From the project root, run the following with Python 3.10 or newer. The preview reads only the configuration. It needs no key.

```sh
python3 -I scripts/monitor.py --config ../monitor.json
```

The example plans three conditions, 24 requests and $0.256 in reserves. One condition is a distinct model, requested tag and requested effort. The watchlist supports up to 512 conditions. For example, 20 models with two providers and two efforts each plan 640 sequential requests. Start small enough to fit the workflow’s three-hour timeout.

## Set a spending limit

Amounts are integer millionths of a US dollar. Set `reserve_micros` per request to cover input, maximum completion, reasoning and any request fees at the selected endpoint. Refresh the price and `price_until` after checking the provider. The date is inclusive in UTC. Tapelint does not fetch or guarantee a price.

Each run has a dispatch threshold of `stop_micros`, at most $5. A condition starts only if all eight reserves fit the remaining threshold. A skipped condition leaves room for later, cheaper ones. After each batch, the monitor subtracts reported costs. Missing cost, a reserve overrun, a stopped audit or a failed subprocess halts subsequent dispatch. A provider can charge more than the reserve, and a lost response can still cost money. **Use a dedicated spending-limited key.** Each new workflow dispatch has a fresh threshold.

For a paid local run, supply `OPENROUTER_API_KEY` through your environment and use a trusted build of `tapelint`. Copy the preview’s approval value after reviewing the plan. It is tied to the configuration, pack and UTC day. Choose a new output path.

```sh
python3 -I scripts/monitor.py --config ../monitor.json --bin target/release/tapelint \
  --approve REVIEWED_DIGEST --output ../snapshot.json
```

## Enable GitHub Actions

1. Add the dedicated key as the repository secret `OPENROUTER_API_KEY`. Set the Actions variable `TAPELINT_MONITOR` to the reviewed JSON. Treat all identifiers and aggregates as public, including in workflow artifacts.
2. Set `ENABLE_MONITOR` to `true` to authorize paid runs of [Provider scorecard](../.github/workflows/scorecard.yml) on `main`. It runs Mondays at 06:23 UTC and can also be started manually. Remove the variable to pause. A GitHub schedule may be delayed or skipped.
3. By default the job uploads a validated snapshot for seven days. Download it, then run `python3 -I scripts/monitor.py --publish ../snapshot.json` with the path to the extracted JSON to update the two local reports without a network call.
4. Optionally set `PUBLISH_MONITOR` to `true` to let a separate job commit those two reports directly to `main`. This requires branch write access. A rejected push leaves the artifact available. Hosting the files in `docs/observatory/` together on a static site is a separate step.

The workflow skips rerun attempts. A committed snapshot blocks a new run in the same UTC week. An artifact alone cannot prevent another manual dispatch. The observatory keeps up to 52 snapshots. History in Git lasts longer. The monitor stores identifiers, date, task pack, dispatch direction, status, counts and reported cost. For measured routes it also records a request plan digest and bounded per-task checks. [Verify the plan](observatory/README.md#verify-a-measured-request-plan) offline. Prompts, response text and credentials stay out of the reports.

The separate `tapelint scorecard` command still uses `TAPELINT_ROUTES` for up to four routes and makes paid requests for order, token, load and prefix checks. The workflow uses the audit pack below. Existing `ENABLE_SCORECARD` settings do not enable it.

## Interpret the evidence

Each condition runs `dependencies@1` with fallback disabled. Six requests ask for two inputs, their difference and a copy of that result. They vary declared order and required order and include repeats. Two more compute counters before taking their difference. Across consecutive UTC weeks the monitor alternates forward and reverse task dispatch for every condition. This balances early and late positions over time. The provider or model may also change between weeks.

- **Valid / planned** requires the expected model and provider on a successful receipt, normal completion and a schema-valid reply. Skipped or unverified calls cannot count as successes.
- **Order** compares the observed keys across all eight valid replies with the declared, alphabetical and required sequences. Mixed fits no one pattern. Incomplete leaves the classification open. A pattern cannot identify which component reordered the keys.
- **All fields correct / valid** checks the two inputs, result and copy against independently computed values. A copied wrong result is internally consistent with the returned inputs, yet wrong against the reference. Use both coverage and correctness before drawing conclusions.
- **Likely exhaustion** counts empty responses that hit the completion limit with at least 95% of reported completion tokens spent on reasoning and a length finish. Missing text under the same conditions is possible exhaustion. These are symptoms. Requested effort may differ from actual behavior.

Treat a shift as a prompt to reproduce it with the same controls and your own workload. Eight related checks cannot estimate a provider-wide failure rate.
