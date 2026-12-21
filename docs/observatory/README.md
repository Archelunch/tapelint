# Reproduce the provider observatory examples

The six example weeks are fictional. Tapelint’s native evaluator scores all 304 synthetic replies. A square shows one route, effort and week. Select it, then choose **Inspect eight replies** to see which values and key orders changed. Open the file list below the replies for the exact SHA-256 digests.

From the repository root, use Python 3.10 or later with a [locally built CLI](../build.md). The verifier sends no requests and passes no credentials to its subprocesses.

```sh
python3 -I scripts/monitor.py --verify-demo --bin target/release/tapelint
python3 -I scripts/monitor.py --verify-demo --bin target/release/tapelint --output demo-export
```

The second command needs a new output directory. The export includes a manifest and three files per square. For example, the first route on February 9 has these files.

| File | Contents |
| --- | --- |
| `2026-02-09-1.plan.json` | Ordered native tasks including request bodies, schemas and references |
| `2026-02-09-1.jsonl` | Eight synthetic case and attempt records, one per line in dispatch order |
| `2026-02-09-1.score.json` | Native verdicts and aggregate counts |

Replay just that condition from the exported file.

```sh
target/release/tapelint audit --model example/atlas --provider east/fast \
  --provider-name 'Example East' --effort low --format json \
  --records demo-export/2026-02-09-1.jsonl
```

The return order is alphabetical on all eight replies. Five match the reference. The other three subtract the wrong source values correctly and repeat the wrong result. To trace one observation, match the task’s display position to the JSONL line and the score item’s `position`. The plan lists tasks in dispatch order. The score list uses canonical task order.

## How the fixture works

[recipe.json](recipe.json) defines `synthetic-routes@1` for the `dependencies@1` task pack. Each condition lists a fictional model, provider tag, effort, six order codes and six counts of injected errors. Weeks alternate direction with the same UTC rule as the weekly monitor. The route number in each filename is its one-based position in the recipe.

- `P` follows the declared order, `A` sorts keys and `R` follows the required list.
- `M` alternates declared and sorted order. `?` ends the last two replies at the token limit with empty and missing text. A dash omits the condition.
- For the first specified number of replies in that week’s dispatch order, the generator increments the left input by one, recomputes the difference, then copies it. All other usable replies use the reference. The scorer determines the displayed pattern and counts.
- The verifier regenerates every plan and record, scores each condition using `audit --records` and compares the complete embedded synthetic payload byte for byte. Digests cover the exact exported file bytes, including the final newline. The recipe digest covers the checked-in bytes. Changes can reflect serialization or evaluator changes. They cannot authenticate provider behavior.

After an intentional recipe or scorer change, inspect the differences from `python3 -I scripts/monitor.py --rebuild-demo --bin target/release/tapelint` and verify again. Only the synthetic section of the local page changes. Never use production captures as demo inputs.

The [weekly monitor](../scorecard.md) has a separate history of aggregate counts and bounded task checks. The page hides examples when measured history is present. The verifier never reads provider logs or attempts to reconstruct measured replies.

## Verify a measured request plan

For a measured condition, choose **Inspect task checks**. The displayed command, for example `python3 -I scripts/monitor.py --verify-plan 2026-01-05/1`, takes the snapshot date and one-based route number in the unfiltered history. It rebuilds the native audit preview and compares its SHA-256 digest with the published digest. Use `--output plan.json` to save the matched plan to a new file. The digest covers compact, order-preserving ASCII JSON plus a newline for the plan version, pack, model, routing tag, expected display name, effort, direction and ordered tasks. Approval tokens, expiration times, spending thresholds and credentials are excluded.

For each task, measured snapshots can publish only ten boolean outcomes, encoded in `task_flags` from bit zero upward in this order — sent, verified, valid, exact order, result correct, all correct, copied wrong, likely exhaustion, possible exhaustion and unpriced. Entries use canonical pack order. The page shows them in dispatch order. The monitor checks that the task flags agree with the aggregate counts. Older snapshots and skipped routes can have aggregate counts alone.

Matching a digest establishes that the same planned requests can be generated. It cannot verify dispatch or attribution. Rescoring requires an operator’s private response records. Those records are never published here.
