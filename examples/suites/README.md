# Try the five suites

Run these commands from the repository root. Each [JSON configuration](../../crates/tapelint-eval/suites/) includes four to eight examples, their reference values and three orders to compare.

```sh
tapelint eval --suite invoices --records examples/suites/invoices.jsonl
tapelint eval --suite invoices --records examples/suites/invoices.jsonl --format json
tapelint eval --suite support
tapelint eval --suite inventory
tapelint eval --suite stock --validate-grader
tapelint eval --suite ledger --validate-grader
```

The twelve invoice receipts are hand-designed examples. In `invoices-1` the original reply copies 85 cents of tax as 80, then correctly adds 80 to 1,200. The arithmetic check passes and the reference check fails. In `invoices-3` the alphabetical reply adds incorrectly. The alternative gets one invoice right that the original missed but misses another the original got right.

The support and inventory commands print plans. Copy any suite, edit its inputs and [run your own experiment](../../docs/experiments.md). Changed prediction inputs require new receipts.
