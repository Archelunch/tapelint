//! Expand the independent watch packs without contacting any service.
use crate::offline::{Format, output};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::PathBuf, process::ExitCode};
use tapelint_eval::{parse, study::Study};

#[derive(clap::Args, Debug)]
pub struct Watch {
    #[arg(long,value_parser=["watch"])]
    suite: String,
    #[arg(long, required_unless_present = "current", conflicts_with = "current")]
    plan: bool,
    #[arg(long)]
    catalog: PathBuf,
    #[arg(long)]
    current: Option<PathBuf>,
    #[arg(long, requires = "current")]
    previous: Option<PathBuf>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u8,
    date: String,
    phase: String,
    routes: Vec<Route>,
    #[serde(default)]
    candidates: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    model: String,
    provider: String,
    levels: Vec<String>,
    baseline: String,
    numeric: bool,
    #[serde(default)]
    blocked: bool,
    #[serde(default)]
    unsupported: Vec<String>,
    price_until: Option<String>,
    reserve_micros: Option<u64>,
}
fn date(s: &str) -> bool {
    let Ok([y, m, d]) = s
        .split('-')
        .filter_map(|n| n.parse::<u32>().ok())
        .collect::<Vec<_>>()
        .try_into() as Result<[u32; 3], _>
    else {
        return false;
    };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    s == format!("{y:04}-{m:02}-{d:02}")
        && y >= 1970
        && d > 0
        && d <= match m {
            2 => 28 + u32::from(leap),
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => 0,
        }
}
fn expand(c: &Catalog) -> Result<Value, String> {
    if c.version != 1
        || !date(&c.date)
        || !matches!(c.phase.as_str(), "discovery" | "confirmation")
        || c.routes.is_empty()
        || c.routes.len() > 256
    {
        return Err("invalid catalog".into());
    }
    let mut slots = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut total = 0u64;
    let mut eligible = 0;
    for r in &c.routes {
        if r.model.is_empty()
            || r.provider.is_empty()
            || !r.levels.contains(&r.baseline)
            || r.levels.len() > 8
            || r.unsupported.iter().any(|l| {
                !r.levels.contains(l) && !matches!(l.as_str(), "reserve256" | "reserve512")
            })
        {
            return Err("invalid route".into());
        }
        let skip = match (&r.price_until, r.reserve_micros) {
            (Some(d), Some(p)) if date(d) && p > 0 => {
                if d < &c.date {
                    Some("stale_price")
                } else {
                    None
                }
            }
            _ => Some("unknown_price"),
        };
        let mut add = |task: &str,
                       level: &str,
                       limit: u32,
                       cap: Option<u32>|
         -> Result<(), String> {
            let key = format!("{}/{task}/{level}/{limit}", r.model);
            if !seen.insert((key.clone(), r.provider.clone())) {
                return Err("duplicate route setting".into());
            }
            let skip = if r.blocked {
                Some("blocked")
            } else if r.unsupported.iter().any(|v| v == level) {
                Some("unsupported")
            } else {
                skip
            };
            if skip.is_none() {
                eligible += 1;
                total = total
                    .checked_add(r.reserve_micros.unwrap())
                    .ok_or("cost overflow")?
            }
            let effort = (level != "default" && cap.is_none()).then_some(level);
            let pack = match task {
                "stock_early" | "stock_late" => "inventory@1",
                "enum0" | "enum1" => "schema@1",
                _ => "short_answer@1",
            };
            slots.push(json!({"key":key,"pack":pack,"model":r.model,"requested":r.provider,"task":task,"limit":limit,"setting":level,"effort":effort,"cap":cap,"skip":skip}));
            Ok(())
        };
        for level in &r.levels {
            if !matches!(
                level.as_str(),
                "default" | "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
            ) {
                return Err("unknown effort".into());
            }
            for task in ["stock_early", "stock_late", "registers", "bounded"] {
                add(task, level, 2048, None)?
            }
        }
        for task in ["enum0", "enum1"] {
            add(task, &r.baseline, 2048, None)?
        }
        for task in ["registers", "bounded"] {
            add(task, &r.baseline, 4096, None)?;
            if r.numeric {
                for reserve in [256, 512] {
                    add(
                        task,
                        &format!("reserve{reserve}"),
                        2048,
                        Some(2048 - reserve),
                    )?
                }
            }
        }
    }
    Ok(
        json!({"version":1,"date":c.date,"phase":c.phase,"candidates":c.candidates,"planned":slots.len(),"eligible":eligible,"reserve_micros":total,"slots":slots,"dispatched":0}),
    )
}
fn read(path: PathBuf) -> Result<Study, String> {
    let f = std::fs::File::open(path).map_err(|_| "cannot open study")?;
    let metadata = f.metadata().map_err(|_| "cannot inspect study")?;
    if !metadata.is_file() {
        return Err("expected regular file".into());
    }
    if metadata.len() == 0 {
        return Ok(Study::default());
    }
    Study::read(std::io::BufReader::new(f))
}
fn report(args: Watch) -> Result<Value, String> {
    let text = std::fs::read_to_string(args.catalog).map_err(|_| "cannot read catalog")?;
    let catalog: Catalog =
        serde_json::from_value(parse(&text)?).map_err(|_| "invalid catalog fields")?;
    let mut plan = expand(&catalog)?;
    if let Some(path) = args.current {
        let s = read(path)?;
        if s.metadata.iter().any(|m| m["date"] != catalog.date) {
            return Err("current capture date must match the catalog date".into());
        }
        let mut observed = 0;
        let mut lookup: std::collections::HashMap<&str, Vec<usize>> =
            std::collections::HashMap::new();
        for (i, r) in s.reports.iter().enumerate() {
            lookup.entry(&r.id).or_default().push(i);
        }
        let mut covered = vec![false; s.reports.len()];
        for slot in plan["slots"].as_array_mut().unwrap() {
            let mut ids = vec![];
            let mut changes = vec![];
            for &i in lookup
                .get(slot["key"].as_str().unwrap())
                .into_iter()
                .flatten()
            {
                if ["requested", "model", "setting", "limit", "cap"]
                    .iter()
                    .all(|field| slot[field] == s.metadata[i][field])
                {
                    covered[i] = true;
                    ids.push(i);
                } else {
                    changes.push(i);
                }
            }
            if !ids.is_empty() {
                observed += 1;
            }
            slot["status"] = json!(if !ids.is_empty() {
                "observed"
            } else if changes.is_empty() {
                "missing"
            } else {
                "conditions_changed"
            });
            slot["evidence"] = json!(ids);
            slot["other_conditions"] = json!(changes);
        }
        plan["observed"] = json!(observed);
        plan["outside_plan"] = json!(
            covered
                .iter()
                .enumerate()
                .filter_map(|(i, ok)| (!ok).then_some(i))
                .collect::<Vec<_>>()
        );
        plan["current"] = s.replay();
        if let Some(before) = args.previous {
            let previous = read(before)?;
            if previous.metadata.iter().any(|m| {
                m["date"]
                    .as_str()
                    .is_none_or(|d| !date(d) || d >= catalog.date.as_str())
            }) {
                return Err("expected earlier capture dates".into());
            }
            plan["comparison"] = previous.compare(&s, false)?
        }
    }
    Ok(plan)
}
pub fn run(args: Watch) -> ExitCode {
    output(report(args).map(|v| (v, false)), Format::Json, false)
}
