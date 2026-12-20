# Refreshing the provider scorecard

The [snapshot](PROVIDER_SCORECARD.md) summarizes responses from named OpenRouter routes. Each route is a model ID and an exact provider name. Use public identifiers only. Both appear in the committed report.

## Configure GitHub Actions

1. Add a dedicated, spending-limited key as the repository secret `OPENROUTER_API_KEY`.
2. Set the Actions variable `TAPELINT_ROUTES` to a JSON array of one to four distinct routes. Replace the placeholders in `[{"model":"vendor/model","provider":"Provider"}]`.
3. Set the Actions variable `ENABLE_SCORECARD` to `true`. Run **Provider scorecard** manually on `main` to check the configuration. The [workflow](../.github/workflows/scorecard.yml) is scheduled for Mondays at 06:23 UTC. Remove the enable variable to pause refreshes.

The workflow needs permission to push the snapshot to `main`. A rejected push leaves the previous file in place. To preview the same measurements locally, export the key and route list in your shell and run `tapelint scorecard`. This also makes paid requests.

## Reading the results

Each route uses two repetitions of seven checks, for 14 calls per route and up to 56 calls per run. Each call requests a 2,048-token completion cap with a 30-second timeout. Charges depend on the route and actual usage.

- **Key order** compares returned top-level and nested fields with the schema. **Sorted** counts alphabetically reordered responses.
- **Shared** and **reserved** compare a shared completion budget with a requested 256-token reserve. **Reasoning cap ignored** counts reported usage more than 32 tokens above the requested reasoning cap.
- **Load** checks simultaneous requests for malformed or incomplete responses.
- **Prefix variants** compare order, signed changes and final balance on the same inputs with three naming conventions.

**Passed** counts calls that meet the checks for their row. **Over cap** uses only calls with reported completion usage. **Peak tokens** is the largest reported completion count. A dash means unavailable or inapplicable. These small samples describe one run and cannot establish a provider-wide failure rate.

The command disables fallback routing. Missing or unexpected provider attribution, incomplete runs and transport failures abort the refresh. Complete results include failed checks. The workflow commits aggregate counts and route names only, omitting prompts, response bodies and credentials.
