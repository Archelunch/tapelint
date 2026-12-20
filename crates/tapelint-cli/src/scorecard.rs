use clap::ValueEnum;
use indexmap::IndexMap;
use serde::Serialize;
use tapelint_probe::{
    CombinedProbeReport, KeyOrderProbeReport, LoadProbeReport, PrefixProbeReport, ProbeConfig,
    StarvationProbeReport,
};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CardFormat {
    Json,
    Markdown,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Report {
    Key(KeyOrderProbeReport),
    Load(LoadProbeReport),
    Starvation(StarvationProbeReport),
    Prefix(PrefixProbeReport),
    All(Box<CombinedProbeReport>),
}

#[derive(Default, Serialize)]
struct Row {
    suite: String,
    provider: Option<String>,
    calls: usize,
    passed: usize,
    usage_reported: usize,
    overshoots: usize,
    max_completion_tokens: Option<u64>,
    alphabetical: Option<usize>,
    cap_ignored: Option<usize>,
    order_preserved: Option<usize>,
    deltas_exact: Option<usize>,
    final_exact: Option<usize>,
}

#[derive(Serialize)]
pub struct Scorecard<'a> {
    model: &'a str,
    max_tokens: u32,
    pub healthy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    route_status: Option<&'static str>,
    rows: Vec<Row>,
}

impl Report {
    pub fn healthy(&self) -> bool {
        match self {
            Self::Key(r) => r.healthy,
            Self::Load(r) => r.healthy,
            Self::Starvation(r) => r.healthy,
            Self::Prefix(r) => r.healthy,
            Self::All(r) => r.healthy,
        }
    }

    pub fn scorecard<'a>(&self, cfg: &'a ProbeConfig) -> Scorecard<'a> {
        let mut groups: IndexMap<(&str, Option<&str>), Row> = IndexMap::new();
        fn record<'a, 'b>(
            groups: &'b mut IndexMap<(&'a str, Option<&'a str>), Row>,
            suite: &'a str,
            provider: Option<&'a str>,
            tokens: Option<u64>,
            ok: bool,
            cap: u32,
        ) -> &'b mut Row {
            let row = groups.entry((suite, provider)).or_insert_with(|| Row {
                suite: suite.to_owned(),
                provider: provider.map(str::to_owned),
                ..Row::default()
            });
            row.calls += 1;
            row.passed += usize::from(ok);
            row.usage_reported += usize::from(tokens.is_some());
            row.overshoots += usize::from(tokens.is_some_and(|n| n > u64::from(cap)));
            row.max_completion_tokens = row.max_completion_tokens.max(tokens);
            row
        }
        let (key, starve, load, prefix) = match self {
            Self::Key(r) => (Some(r), None, None, None),
            Self::Load(r) => (None, None, Some(r), None),
            Self::Starvation(r) => (None, Some(r), None, None),
            Self::Prefix(r) => (None, None, None, Some(r)),
            Self::All(r) => (
                r.key_order.as_ref(),
                r.starvation.as_ref(),
                r.load.as_ref(),
                None,
            ),
        };
        if let Some(r) = key {
            for f in &r.findings {
                let row = record(
                    &mut groups,
                    "key-order",
                    f.provider.as_deref(),
                    f.completion_tokens,
                    f.ok,
                    cfg.max_tokens,
                );
                *row.alphabetical.get_or_insert(0) +=
                    usize::from(f.top_level_alphabetical || f.nested_alphabetical);
                let comparable = !f.observed_top_keys.is_empty()
                    && !f.failure_kinds.iter().any(|kind| {
                        matches!(
                            kind.as_str(),
                            "missing_keys"
                                | "missing_nested_keys"
                                | "empty_nested_steps"
                                | "invalid_nested_type"
                        )
                    });
                *row.order_preserved.get_or_insert(0) +=
                    usize::from(comparable && !f.top_level_reordered && !f.nested_reordered);
            }
        }
        if let Some(r) = starve {
            for f in &r.findings {
                let row = record(
                    &mut groups,
                    &f.arm,
                    f.provider.as_deref(),
                    f.completion_tokens,
                    f.ok,
                    cfg.max_tokens,
                );
                if f.arm == "reserved" {
                    *row.cap_ignored.get_or_insert(0) +=
                        usize::from(f.failure_kinds.iter().any(|k| k == "cap_ignored"));
                }
            }
        }
        if let Some(r) = load {
            for f in &r.findings {
                record(
                    &mut groups,
                    "load",
                    f.provider.as_deref(),
                    f.completion_tokens,
                    f.ok,
                    cfg.max_tokens,
                );
            }
        }
        if let Some(r) = prefix {
            for f in &r.findings {
                let row = record(
                    &mut groups,
                    f.arm,
                    f.provider.as_deref(),
                    f.completion_tokens,
                    f.failure_kinds.is_empty(),
                    cfg.max_tokens,
                );
                *row.order_preserved.get_or_insert(0) += usize::from(f.order_preserved);
                *row.deltas_exact.get_or_insert(0) += usize::from(f.deltas_exact);
                *row.final_exact.get_or_insert(0) += usize::from(f.final_exact);
            }
        }
        Scorecard {
            model: &cfg.model,
            max_tokens: cfg.max_tokens,
            healthy: self.healthy(),
            route_status: prefix.map(|r| r.route_status),
            rows: groups.into_values().collect(),
        }
    }
}

fn cell(value: &str) -> String {
    value
        .replace(['\n', '\r'], " ")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('|', "&#124;")
        .replace('[', "&#91;")
        .replace(']', "&#93;")
}

impl Scorecard<'_> {
    pub fn markdown(&self) -> String {
        use std::fmt::Write;
        let mut out = format!(
            "### {} · {} · {} token cap\n\n",
            cell(self.model),
            if self.healthy { "healthy" } else { "unhealthy" },
            self.max_tokens
        );
        if let Some(route) = self.route_status {
            writeln!(out, "Prefix comparison route status is {route}.\n").unwrap();
        }
        out.push_str("| Suite / arm | Provider | Passed | Order | Sorted | Deltas | Final | Reasoning cap ignored | Usage reported | Over cap | Peak tokens |\n|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for row in &self.rows {
            let fraction = |n: Option<usize>| {
                n.map_or_else(|| "—".to_string(), |n| format!("{n}/{}", row.calls))
            };
            writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                row.suite,
                cell(row.provider.as_deref().unwrap_or("unreported")),
                fraction(Some(row.passed)),
                fraction(row.order_preserved),
                fraction(row.alphabetical),
                fraction(row.deltas_exact),
                fraction(row.final_exact),
                fraction(row.cap_ignored),
                fraction(Some(row.usage_reported)),
                if row.usage_reported == 0 {
                    "—".to_owned()
                } else {
                    format!("{}/{}", row.overshoots, row.usage_reported)
                },
                row.max_completion_tokens
                    .map_or_else(|| "—".to_owned(), |n| n.to_string())
            )
            .unwrap();
        }
        out
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    model: String,
    provider: String,
}

fn routes(input: &str) -> Result<Vec<Route>, &'static str> {
    let routes: Vec<Route> = serde_json::from_str(input).map_err(|_| "invalid route list")?;
    let mut seen = std::collections::HashSet::new();
    let valid = |s: &str| {
        !s.is_empty()
            && s.len() <= 128
            && s.trim() == s
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./: ()+".contains(c))
    };
    if !(1..=4).contains(&routes.len())
        || routes.iter().any(|r| {
            !valid(&r.model) || !valid(&r.provider) || !seen.insert((&r.model, &r.provider))
        })
    {
        return Err("expected one to four distinct model/provider pairs");
    }
    Ok(routes)
}

/// Build the entire snapshot before writing anything. Unhealthy observations
/// are useful, but an unverified provider must never replace a known route.
pub async fn refresh(input: &str, mut config: ProbeConfig) -> Result<String, &'static str> {
    let routes = routes(input)?;
    if config.api_key.trim().is_empty() {
        return Err("missing scorecard API key");
    }
    let mut out = String::from(
        "# Provider scorecard\n\n[Method and refresh configuration](scorecard.md)\n\n",
    );
    for route in routes {
        config.model = route.model;
        config.extra_body = Some(serde_json::Map::from_iter([(
            "provider".into(),
            serde_json::json!({"order":[route.provider],"allow_fallbacks":false}),
        )]));
        let all = tapelint_probe::run_all_probes(&config)
            .await
            .map_err(|_| "probe failed")?;
        let mut card = Report::All(Box::new(all)).scorecard(&config);
        if !card.attributed_to(&route.provider, 4 * config.reps) {
            return Err("incomplete or misrouted probe suite");
        }
        let prefix = tapelint_probe::run_prefix_probe(&config)
            .await
            .map_err(|_| "prefix probe failed")?;
        let comparison = Report::Prefix(prefix).scorecard(&config);
        if comparison.route_status != Some("consistent")
            || !comparison.attributed_to(&route.provider, 3 * config.reps)
        {
            return Err("incomplete or misrouted prefix comparison");
        }
        card.rows.extend(comparison.rows);
        card.healthy &= comparison.healthy;
        out.push_str(&card.markdown());
        out.push('\n');
    }
    Ok(out)
}

impl Scorecard<'_> {
    fn attributed_to(&self, provider: &str, calls: usize) -> bool {
        self.rows
            .iter()
            .all(|r| r.provider.as_deref() == Some(provider))
            && self.rows.iter().map(|r| r.calls).sum::<usize>() == calls
    }
}

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ROUTES: &str = r#"[{"model":"vendor/model","provider":"Mock"}]"#;

    #[tokio::test]
    async fn invalid_routes_and_missing_key_stop_before_probing() {
        for input in [
            "[]",
            r#"[{"model":"m","provider":"p|broken"}]"#,
            r#"[{"model":"m","provider":"p","allow_fallbacks":true}]"#,
            r#"[{"model":"m","provider":"p"},{"model":"m","provider":"p"}]"#,
        ] {
            assert!(routes(input).is_err());
        }
        let config = ProbeConfig {
            api_key: String::new(),
            ..Default::default()
        };
        assert!(refresh(ROUTES, config).await.is_err());
    }

    #[tokio::test]
    async fn refresh_requires_attributed_calls_and_only_returns_aggregates() {
        for (count, provider) in [(14, "Mock"), (8, "Unexpected")] {
            let (base_url, server) = support::mock_provider(count, provider, |request| {
                assert_eq!(request["model"], "vendor/model");
                assert_eq!(
                    request["provider"],
                    json!({"order":["Mock"],"allow_fallbacks":false})
                );
                assert_eq!(request["max_tokens"], 2048);
            });
            let config = ProbeConfig {
                base_url,
                api_key: "mock-key".into(),
                reps: 2,
                concurrency: 2,
                timeout_secs: 3,
                ..Default::default()
            };
            let result = refresh(ROUTES, config).await;
            if provider == "Mock" {
                let card = result.unwrap();
                assert!(card.contains("unhealthy"));
                assert_eq!(card.matches("| Mock |").count(), 7);
                assert!(!card.contains("mock-key") && !card.contains("private mock content"));
            } else {
                assert_eq!(result.unwrap_err(), "incomplete or misrouted probe suite");
            }
            server.join().unwrap();
        }
    }
}
