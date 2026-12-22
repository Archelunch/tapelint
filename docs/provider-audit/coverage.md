# OpenRouter audit coverage

**19–21 December 2026** · [Interactive results](https://pavlukhinlab.com/tapelint/provider-audit/) · [Methods](README.md) · [Endpoint tags and results (CSV)](routes.csv)

Find a model in the first table or [look up a provider](#by-provider) to see the models we requested there. Counts refer to routes, each defined by a model ID and endpoint tag. One provider can have several tags for the same model.

| Coverage | Listed | Tried | Matched | Usable |
| --- | ---: | ---: | ---: | ---: |
| Models | 20 | 20 | 20 | 20 |
| Provider names | 65 | 65 | 63 | 62 |
| Routes | 258 | 253 | 245 | 244 |

**Tried** means we sent a request. **Matched** means at least one response identified the requested model and provider. **Usable** additionally requires a normal completion and parseable, duplicate-free JSON with the expected fields and types. A usable answer can still be wrong.

Five inactive tags received no requests. Of the 253 routes we tried, 237 used strict schemas and 16 used prompt instructions alone. The [eight order checks](README.md#alphabetical-output) apply only to strict schemas.

## By model

The publisher is the namespace in the model ID. The providers column counts distinct names we tried. For instance, Kimi K3.1 Pro had 43 tags across 28 provider names.

| Model ID | Providers | Listed | Tried | Matched | Usable |
| --- | ---: | ---: | ---: | ---: | ---: |
| `amazon/ergo-1.0` | 9 | 12 | 12 | 12 | 12 |
| `anthropic/claude-haiku-5.5` | 5 | 5 | 5 | 5 | 5 |
| `anthropic/claude-sonnet-5.5` | 5 | 5 | 5 | 5 | 5 |
| `deepseek/deepseek-v4.1-flash-1214` | 42 | 63 | 62 | 59 | 59 |
| `google/gemini-helium` | 2 | 5 | 5 | 5 | 5 |
| `google/gemma-4-31b-it` | 20 | 23 | 23 | 22 | 21 |
| `meta/muse-glimmer-1.5` | 3 | 3 | 3 | 3 | 3 |
| `mistralai/mistral-5-flash` | 1 | 2 | 2 | 1 | 1 |
| `mistralai/mistral-5-nano` | 1 | 2 | 2 | 1 | 1 |
| `moonshotai/kimi-k3.1-pro` | 28 | 43 | 43 | 43 | 43 |
| `nvidia/nemotron-3-super-120b-a12b` | 1 | 3 | 3 | 3 | 3 |
| `nvidia/nemotron-3-ultra-550b-a55b` | 5 | 8 | 8 | 8 | 8 |
| `openai/gpt-5.6-luna` | 3 | 5 | 5 | 5 | 5 |
| `openai/gpt-5.6-terra` | 2 | 4 | 4 | 4 | 4 |
| `openai/gpt-6.2-sol` | 4 | 6 | 6 | 6 | 6 |
| `prime-intellect/intellect-4` | 1 | 1 | 1 | 1 | 1 |
| `qwen/qwen3.8-flash` | 1 | 2 | 2 | 2 | 2 |
| `qwen/qwen4-35b-a3b` | 16 | 18 | 18 | 18 | 18 |
| `qwen/qwen4-max` | 1 | 2 | 2 | 2 | 2 |
| `z-ai/glm-5.3-flash` | 33 | 46 | 42 | 40 | 40 |

## By provider

These are service names from the catalog. The last column lists models we tried, including requests without a usable response. Filter [routes.csv](routes.csv) by `provider` and `model` to check the individual tags.

DeepSeek and OpenInference returned no matching response on their requested routes. The DeepSeek **model** was also served by other providers. SambaNova returned 11 matching replies to prompt-only requests for Gemma 4, all of which failed JSON parsing.

| Provider | Listed | Tried | Matched | Usable | Models requested |
| --- | ---: | ---: | ---: | ---: | --- |
| AkashML | 4 | 4 | 4 | 4 | Ergo 1.0, Gemma 4 31B IT, Kimi K3.1 Pro, Qwen4 35B A3B |
| Alibaba | 8 | 8 | 8 | 8 | DeepSeek V4.1 Flash (1214), Kimi K3.1 Pro, Qwen3.8 Flash, Qwen4 35B A3B, Qwen4 Max |
| Amazon Bedrock | 9 | 9 | 9 | 9 | Claude Haiku 5.5, Claude Sonnet 5.5, Ergo 1.0, GPT-5.6 Luna, GPT-6.2 Sol, Gemma 4 31B IT, Kimi K3.1 Pro |
| Anthropic | 2 | 2 | 2 | 2 | Claude Haiku 5.5, Claude Sonnet 5.5 |
| Anyscale | 1 | 1 | 1 | 1 | DeepSeek V4.1 Flash (1214) |
| Azure | 6 | 6 | 6 | 6 | Claude Haiku 5.5, Claude Sonnet 5.5, GPT-5.6 Luna, GPT-5.6 Terra, GPT-6.2 Sol, Kimi K3.1 Pro |
| Baidu | 1 | 1 | 1 | 1 | GLM 5.3 Flash |
| BaseTen | 6 | 6 | 5 | 5 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Kimi K3.1 Pro, Nemotron 3 Ultra 550B A55B |
| Chutes | 4 | 4 | 4 | 4 | DeepSeek V4.1 Flash (1214), Ergo 1.0, Gemma 4 31B IT, Qwen4 35B A3B |
| Claude Platform on AWS | 2 | 2 | 2 | 2 | Claude Haiku 5.5, Claude Sonnet 5.5 |
| Cloudflare | 1 | 1 | 1 | 1 | DeepSeek V4.1 Flash (1214) |
| Cohere | 2 | 2 | 2 | 2 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash |
| CoreWeave | 5 | 5 | 5 | 5 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Gemma 4 31B IT, Nemotron 3 Ultra 550B A55B, Qwen4 35B A3B |
| Crusoe | 3 | 3 | 3 | 3 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Gemma 4 31B IT |
| Darkbloom | 1 | 1 | 1 | 1 | Qwen4 35B A3B |
| DeepInfra | 15 | 15 | 15 | 15 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Gemma 4 31B IT, Kimi K3.1 Pro, Muse Glimmer 1.5, Nemotron 3 Super 120B A12B, Nemotron 3 Ultra 550B A55B, Qwen4 35B A3B |
| DeepSeek | 1 | 1 | 0 | 0 | DeepSeek V4.1 Flash (1214) |
| DekaLLM | 1 | 1 | 1 | 1 | DeepSeek V4.1 Flash (1214) |
| DigitalOcean | 3 | 3 | 3 | 3 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Kimi K3.1 Pro |
| Doubleword | 7 | 7 | 7 | 7 | DeepSeek V4.1 Flash (1214), Ergo 1.0, GLM 5.3 Flash, Kimi K3.1 Pro |
| Featherless | 4 | 4 | 4 | 4 | DeepSeek V4.1 Flash (1214), Gemma 4 31B IT, Kimi K3.1 Pro, Qwen4 35B A3B |
| Fireworks | 20 | 17 | 17 | 17 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Kimi K3.1 Pro, Nemotron 3 Ultra 550B A55B |
| Friendli | 2 | 2 | 2 | 2 | GLM 5.3 Flash, Gemma 4 31B IT |
| Google | 5 | 5 | 5 | 5 | Claude Haiku 5.5, Claude Sonnet 5.5, GPT-6.2 Sol, Gemini Helium |
| Google AI Studio | 3 | 3 | 3 | 3 | Gemini Helium |
| Hyperbolic | 2 | 2 | 2 | 2 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash |
| Inceptron | 2 | 2 | 2 | 2 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash |
| Inferact vLLM | 4 | 4 | 4 | 4 | DeepSeek V4.1 Flash (1214), Gemma 4 31B IT, Kimi K3.1 Pro |
| InferenceNet | 12 | 12 | 12 | 12 | DeepSeek V4.1 Flash (1214), Ergo 1.0, GLM 5.3 Flash, Kimi K3.1 Pro |
| Inworld | 5 | 5 | 5 | 5 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Gemma 4 31B IT, Muse Glimmer 1.5, Qwen4 35B A3B |
| Io Net | 3 | 3 | 3 | 3 | Kimi K3.1 Pro, Muse Glimmer 1.5, Qwen4 35B A3B |
| Ionstream | 2 | 2 | 2 | 2 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash |
| KT | 4 | 3 | 3 | 3 | Gemma 4 31B IT, Kimi K3.1 Pro, Nemotron 3 Ultra 550B A55B |
| Makora | 5 | 4 | 4 | 4 | GLM 5.3 Flash, Gemma 4 31B IT, Kimi K3.1 Pro, Qwen4 35B A3B |
| Mistral | 6 | 6 | 3 | 3 | GLM 5.3 Flash, Mistral 5 Flash, Mistral 5 Nano |
| Modal | 6 | 6 | 6 | 6 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Gemma 4 31B IT, Kimi K3.1 Pro, Qwen4 35B A3B |
| ModelRun | 3 | 3 | 3 | 3 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Gemma 4 31B IT |
| Moonshot AI | 2 | 2 | 2 | 2 | Kimi K3.1 Pro |
| Morph | 5 | 5 | 5 | 5 | DeepSeek V4.1 Flash (1214), Ergo 1.0, Kimi K3.1 Pro, Qwen4 35B A3B |
| Near AI | 1 | 1 | 1 | 1 | GLM 5.3 Flash |
| Nebius | 2 | 2 | 2 | 2 | GLM 5.3 Flash, Kimi K3.1 Pro |
| Nex AGI | 1 | 1 | 1 | 1 | Kimi K3.1 Pro |
| NextBit | 2 | 2 | 2 | 2 | Gemma 4 31B IT, Qwen4 35B A3B |
| OpenAI | 9 | 9 | 9 | 9 | GPT-5.6 Luna, GPT-5.6 Terra, GPT-6.2 Sol |
| OpenInference | 1 | 1 | 0 | 0 | Gemma 4 31B IT |
| Parasail | 5 | 5 | 5 | 5 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Gemma 4 31B IT, Kimi K3.1 Pro |
| Pareto Inference | 2 | 2 | 2 | 2 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash |
| Particle AI | 3 | 3 | 3 | 3 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash |
| Pearl Research | 3 | 3 | 3 | 3 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Qwen4 35B A3B |
| Perplexity | 1 | 1 | 1 | 1 | DeepSeek V4.1 Flash (1214) |
| PrimaLabs | 4 | 4 | 3 | 3 | DeepSeek V4.1 Flash (1214), Ergo 1.0, Kimi K3.1 Pro |
| PrimeIntellect | 6 | 6 | 6 | 6 | DeepSeek V4.1 Flash (1214), Gemma 4 31B IT, Intellect 4, Qwen4 35B A3B |
| Reka | 4 | 4 | 4 | 4 | DeepSeek V4.1 Flash (1214), Ergo 1.0, GLM 5.3 Flash, Kimi K3.1 Pro |
| Relace | 4 | 4 | 4 | 4 | DeepSeek V4.1 Flash (1214), Kimi K3.1 Pro |
| River | 3 | 3 | 3 | 3 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Kimi K3.1 Pro |
| Sail Research | 6 | 6 | 6 | 6 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Kimi K3.1 Pro |
| SambaNova | 1 | 1 | 1 | 0 | Gemma 4 31B IT |
| SiliconFlow | 3 | 3 | 3 | 3 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Gemma 4 31B IT |
| StepFun | 1 | 1 | 1 | 1 | DeepSeek V4.1 Flash (1214) |
| StreamLake | 2 | 2 | 1 | 1 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash |
| Tenstorrent | 1 | 1 | 1 | 1 | DeepSeek V4.1 Flash (1214) |
| Together | 6 | 6 | 6 | 6 | DeepSeek V4.1 Flash (1214), GLM 5.3 Flash, Kimi K3.1 Pro |
| Venice | 2 | 2 | 2 | 2 | DeepSeek V4.1 Flash (1214), Qwen4 35B A3B |
| Wafer | 7 | 7 | 7 | 7 | DeepSeek V4.1 Flash (1214), Ergo 1.0, GLM 5.3 Flash, Kimi K3.1 Pro |
| Z.AI | 1 | 1 | 1 | 1 | GLM 5.3 Flash |

The original snapshot includes 4,901 requests. [Repeat tests](README.md#alphabetical-output) and the [weekly watchlist](../scorecard.md) have separate coverage.
