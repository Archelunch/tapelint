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
        let (healthy, key, starve, load, prefix) = match self {
            Self::Key(r) => (r.healthy, Some(r), None, None, None),
            Self::Load(r) => (r.healthy, None, None, Some(r), None),
            Self::Starvation(r) => (r.healthy, None, Some(r), None, None),
            Self::Prefix(r) => (r.healthy, None, None, None, Some(r)),
            Self::All(r) => (
                r.healthy,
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
            healthy,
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
