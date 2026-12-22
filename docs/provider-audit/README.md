# How OpenRouter endpoints handled field order

[![Two detectives examine the positions of final_answer and steps](cover.png)](https://pavlukhinlab.com/tapelint/provider-audit/)

**19–21 December 2026 · Michael Pavlukhin**

[Interactive article](https://pavlukhinlab.com/tapelint/provider-audit/) · [Models and providers](coverage.md) · [Route data](routes.csv) · [Replay the payouts](payouts/) · [Run a new audit](../audit.md)

Open `docs/provider-audit/index.html` in a browser from a checkout, or [save the standalone HTML file](https://github.com/Archelunch/tapelint/raw/refs/heads/main/docs/provider-audit/index.html) and open it locally. You can search by provider, inspect each control, compare prompts and responses, and export CSV or JSONL. The page runs offline.

## What changed for the same model?

We asked Qwen4 35B A3B to add up settled payments and refunds before reporting the net amount. In one fictional payout, refunds of $12.64 and $0.57 totalled $13.21. With $7.29 in payments, the merchant owed $5.92.

| Requested tag | First field returned | Refunds | Net | Subtraction correct? |
| --- | --- | ---: | --- | --- |
| `primeintellect/fp8` | `payments_cents` | $13.21 | $5.92 debit | Yes |
| `inworld` | `net_cents` | $4.51 | $2.78 credit | Yes |
| `modal/fp8` | `net_cents` | $4.04 | $3.25 credit | Yes |

The two credits used a refund total smaller than the first refund alone. Checking the math against the model's own numbers would approve both. [Compare the four payouts offline](../../README.md#compare-runs) to check the answers against the transactions.

## Alphabetical output

We recorded **258 listings for 20 models across 65 provider names**. A route is one model ID paired with one requested endpoint tag. We disabled fallback and attempted all 253 active routes. On 245, at least one response reported the expected model and provider. A provider name can cover multiple deployments.

Of 237 strict-schema routes, 165 followed the property order, 24 returned alphabetical keys and one followed the `required` list. Another 21 returned a mixture or a different pattern and 26 lacked a usable response for at least one control. We tested 16 routes by prompt alone and skipped five inactive listings.

These are **all 24 routes** that returned alphabetical keys on six original controls and two follow-ups with renamed fields. Each of the seven models also had a route that kept the requested order. The table describes the tested combinations only.

| Provider | Model and requested tag |
| --- | --- |
| Modal | DeepSeek V4.1 Flash (`modal`, `modal/fast`), Gemma 4 31B IT (`modal`), Kimi K3.1 Pro (`modal/mxfp4`), Qwen4 35B A3B (`modal/fp8`), GLM 5.3 Flash (`modal/fp4`) |
| Inworld | DeepSeek V4.1 Flash, Gemma 4 31B IT, Muse Glimmer 1.5, Qwen4 35B A3B and GLM 5.3 Flash (all `inworld`) |
| Wafer | DeepSeek V4.1 Flash (`wafer/mxfp4`, `wafer/us`), GLM 5.3 Flash (`wafer/nvfp4`, `wafer/us`) |
| DigitalOcean | DeepSeek V4.1 Flash, Kimi K3.1 Pro and GLM 5.3 Flash (all `digitalocean`) |
| Baidu | GLM 5.3 Flash (`baidu/fp8`) |
| Google | GPT-6.2 Sol (`google-vertex/global`) |
| Moonshot AI | Kimi K3.1 Pro (`moonshotai/highspeed`) |
| SiliconFlow | Gemma 4 31B IT (`siliconflow/fp8`) |
| StreamLake | DeepSeek V4.1 Flash (`streamlake/fp8`) |
| Venice | DeepSeek V4.1 Flash (`venice/fp8`) |

**Why rename the keys?** In the first six checks, alphabetical order put the difference first. After renaming, it put the copy first. DeepSeek V4.1 Flash on `siliconflow/fp8` appeared alphabetical until the names changed. Kimi K3.1 Pro on `fireworks` followed the required list even when it differed from the properties. For Kimi alone we saw 28 providers and 43 tags.

**Does it persist?** All 494 usable audit replies from the 24 routes were alphabetical, including 470 where the request differed. A separate repeat used 76 cases on each of those routes and seven selected comparisons. On the 24 routes, 1,243 of 1,259 usable replies to nonalphabetical requests came back alphabetically. All 16 exceptions were GLM 5.3 Flash on the two Wafer tags, on account balances with plain field names.

## When did order matter?

- **Simple arithmetic.** In the initial strict-schema tests, 665 of 4,261 usable replies changed order. Only two of those 665 had a wrong value. A change in order alone tells you little about correctness.
- **Dependent fields.** In the harder counter follow-up, 428 of 434 usable replies passed both subtraction and copying checks. Of those 428, **58 had the wrong answer**. One GLM 5.3 Flash reply on `makora/fp4` returned 25, 10, 15 and 15. Replaying the updates gives 36, 51, −15 and −15.
- **Running balances.** With the same prompts and field names, Qwen4 on PrimeIntellect got 16/16 balances right with the steps first and 0/16 with alphabetical fields. Both the top-level and nested orders changed. In a different experiment, adding alphabetical prefixes corrected 70 balances with no losses in 187 usable pairs. Prefixes also change field names.
- **Framework parsing.** In the DSPy example, the raw reply started with `combined`. The parsed prediction showed `left` first. Both reported six letters for RAINBOW. Capture the original assistant text before parsing.
- **Tool inputs.** Ten routes answered all eight parameter-name checks and four letter checks in alphabetical order. Five had preserved output order on the initials task. The replies were plain text and no tool ran. The article lists the ten routes under Methods.

## Delivery and token limits

The original audit made 4,445 requests, followed by 456 renamed-counter requests. The counts below partition those 4,901 attempts. A usable reply required a matching model and provider, normal completion, duplicate-free JSON and the expected fields and types.

| Outcome | Requests |
| --- | ---: |
| Usable, all values correct | 4,753 |
| Usable, at least one wrong value | 83 |
| Length limit with no recorded answer | 26 |
| HTTP 429 | 19 |
| HTTP 404 | 5 |
| JSON parsing failed | 14 |
| Schema validation failed | 1 |

On **20 of the 26 length stops**, the endpoint reported every completion token as reasoning. The capture did not distinguish absent text from an empty string, so these are possible cases of reasoning budget exhaustion. The [route data](routes.csv) separates these from HTTP failures. A 404 can reflect routing restrictions. Thirteen of the 14 parse failures occurred on prompt-only routes.

The 31-route repeat had a separate denominator. Of 2,356 planned cases, 2,340 produced usable replies after follow-up attempts. Fourteen reached the token limit and two remained rate limited. The comparison routes were selected after the first audit. These counts cannot estimate error rates for a provider's other workloads.

## Read the route data

[`routes.csv`](routes.csv) has one row per listing in the original snapshot. Filter `model`, `provider` and `tag` together. A blank control or repeat count means no usable observation or no test, respectively.

- **Delivery** uses `sent`, `matched`, `usable` and `all_values_correct`. The HTTP, length, parse and schema columns give failure counts. `all_reasoning` is a subset of `length_no_text`. `copied_wrong` counts counter replies that passed both internal checks with a wrong answer.
- **Order** spans `third` through `renamed_first`. Letters identify roles in the raw reply. L and R are the inputs, C is the difference and E is the copy. Requested property sequences were `LRCE`, `LRCE`, `LREC`, `LREC`, `CELR`, `LRCE`, `LRCE` and `CLRE`. Alphabetical order was `CELR` for the first six and `ERCL` for the last two. Prompt-only and inactive routes have no strict classification.
- **Repeat** columns count usable cases, correct scores, length stops and rate limits from the separate 76-case test. Each case specifies its scored field or full-record check in the article. Compare the same tasks within a model.

We observed requests and responses. We cannot identify which component changed the field order, what schema reached the model, or whether a route still behaves the same way. The [weekly monitor](../scorecard.md) checks configured routes with eight controls. The broader catalog, tool and framework experiments are separate studies.
