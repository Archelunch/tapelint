//! Simultaneous bounds on paired pass-rate differences. See docs/statistics.md.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub confidence: f64,
    pub min_cases: usize,
    pub min_gain: f64,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            confidence: 0.95,
            min_cases: 20,
            min_gain: 0.02,
        }
    }
}

impl Policy {
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0 < self.confidence && self.confidence < 1.0) {
            return Err("confidence must be strictly between 0 and 1".into());
        }
        if self.min_cases == 0 {
            return Err("min_cases must be positive".into());
        }
        if !(0.0..=1.0).contains(&self.min_gain) {
            return Err("min_gain must be between 0 and 1".into());
        }
        Ok(())
    }
}

// Each independent case contributes one paired score in [-1, 1]. Under a
// candidate mean m the expected product of (1 + bet * (score-m)/(1+m))
// is at most one for every fixed bet when the true mean is at most m.
// Mix the products before testing. Invert the monotone test by bisection.
fn lower_bound(mut scores: Vec<f64>, tail: f64) -> f64 {
    const BETS: [f64; 8] = [1., 0.75, 0.5, 0.25, 0.125, 0.05, 0.01, 0.001];
    scores.sort_unstable_by(f64::total_cmp);
    // Most runs have just three distinct scores, even with thousands of cases.
    let bins: Vec<_> = scores
        .chunk_by(|a, b| a == b)
        .map(|group| (group[0], group.len() as f64))
        .collect();
    let threshold = (BETS.len() as f64 / tail).ln();
    let (mut lo, mut hi) = (-1., 1.);
    for _ in 0..50 {
        let m = (lo + hi) / 2.;
        let evidence = BETS
            .iter()
            .map(|b| {
                let log_product: f64 = bins
                    .iter()
                    .map(|(x, n)| n * (b * ((x - m) / (1. + m))).ln_1p())
                    .sum();
                (log_product - threshold).exp()
            })
            .sum::<f64>();
        if evidence >= 1. {
            lo = m;
        } else {
            hi = m;
        }
    }
    lo
}

type Arms<'a> = BTreeMap<&'a str, Option<&'a Value>>;
type Schedule<'a> = BTreeMap<&'a str, BTreeMap<u64, Arms<'a>>>;

pub(crate) fn compare(rows: &[Value], variants: &[String], policy: &Policy) -> Value {
    let Some((baseline, alternatives)) = variants.split_first() else {
        return json!([]);
    };
    let mut schedule = Schedule::new();
    for row in rows {
        let (Some(id), Some(rep), Some(variant)) = (
            row["id"].as_str(),
            row["replicate"].as_u64(),
            row["variant"].as_str(),
        ) else {
            // Without an identity, no pairing can be established safely.
            schedule.clear();
            break;
        };
        let observed = (row["sent"] == true).then_some(row);
        schedule
            .entry(id)
            .or_default()
            .entry(rep)
            .or_default()
            .entry(variant)
            .and_modify(|v| *v = None)
            .or_insert(observed);
    }
    Value::Array(
        alternatives
            .iter()
            .map(|variant| summarize(&schedule, baseline, variant, alternatives.len(), policy))
            .collect(),
    )
}

/// Identical inputs can still produce different replies. Preserve those
/// measurements, but never recommend a schema change for a no-op.
pub(super) fn suppress_identical(comparisons: &mut Value, tasks: &[Value]) {
    let Some(comparisons) = comparisons.as_array_mut().filter(|v| !v.is_empty()) else {
        return;
    };
    let mut schemas = BTreeMap::new();
    for t in tasks {
        let (Some(id), Some(name), Some(schema)) =
            (t["id"].as_str(), t["variant"].as_str(), t.get("schema"))
        else {
            return;
        };
        // Value equality ignores member order, including in nested objects.
        schemas
            .entry(name)
            .or_insert_with(BTreeMap::new)
            .insert((id, t["replicate"].as_u64()), schema.to_string());
    }
    for pair in comparisons {
        let get = |field: &str| schemas.get(pair[field].as_str()?);
        if let (Some(a), Some(b)) = (get("baseline"), get("variant"))
            && a == b
        {
            pair["recommendation"] = json!("inconclusive");
            pair["reason"] = json!("identical_schemas");
        }
    }
}

/// Pair two validated runs of one frozen design, separately for each schema.
pub(super) fn runs(before: &Value, after: &Value, variants: &[String], policy: &Policy) -> Value {
    let mut by_schema = BTreeMap::<&str, Schedule>::new();
    for (name, report) in [("baseline", before), ("candidate", after)] {
        for row in report["rows"].as_array().unwrap() {
            by_schema
                .entry(row["variant"].as_str().unwrap())
                .or_default()
                .entry(row["id"].as_str().unwrap())
                .or_default()
                .entry(row["replicate"].as_u64().unwrap())
                .or_default()
                .insert(name, (row["sent"] == true).then_some(row));
        }
    }
    let comparisons: Vec<_> = variants
        .iter()
        .map(|name| {
            let mut pair = summarize(
                &by_schema[name.as_str()],
                "baseline",
                "candidate",
                variants.len(),
                policy,
            );
            pair["schema_variant"] = json!(name);
            pair
        })
        .collect();
    let passed = comparisons
        .iter()
        .all(|p| p["unknown"] == 0 && p["loss"] == 0 && p["correctness"]["loss"] == 0);
    json!({"version":1,"baseline":before["summary"],"candidate":after["summary"],"comparisons":comparisons,"passed":passed})
}

fn summarize(
    schedule: &Schedule<'_>,
    baseline: &str,
    variant: &str,
    comparisons: usize,
    policy: &Policy,
) -> Value {
    let measure = |metric: &str| measure(schedule, baseline, variant, comparisons, policy, metric);
    let mut result = measure("passed");
    let mut losses = Vec::new();
    let mut correctness_losses = Vec::new();
    for arms in schedule.values().flat_map(|reps| reps.values()) {
        if let (Some(Some(a)), Some(Some(b))) = (arms.get(baseline), arms.get(variant)) {
            if a["passed"] == true && b["passed"] == false {
                losses.push(b["failure"].clone())
            }
            if a["correct"] == true && b["correct"] == false {
                correctness_losses.push(b["correctness_failure"].clone())
            }
        }
    }
    result["losses"] = json!(losses);
    for (metric, name) in [("accepted", "acceptance"), ("correct", "correctness")] {
        let mut m = measure(metric);
        if name == "correctness" {
            result["reason"] = m["reason"].take();
            result["recommendation"] = m["recommendation"].take();
            m["losses"] = json!(correctness_losses);
        }
        for key in ["reason", "recommendation", "baseline", "variant"] {
            m.as_object_mut().unwrap().remove(key);
        }
        result[name] = m;
    }
    result
}

fn measure(
    schedule: &Schedule<'_>,
    baseline: &str,
    variant: &str,
    comparisons: usize,
    policy: &Policy,
    metric: &str,
) -> Value {
    let (mut gain, mut loss, mut both_pass, mut both_fail, mut unknown) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    let (mut lows, mut highs) = (Vec::new(), Vec::new());
    let mut complete_cases = 0usize;
    for replicates in schedule.values() {
        let (mut lo, mut hi) = (0., 0.);
        for arms in replicates.values() {
            let before = arms
                .get(baseline)
                .copied()
                .flatten()
                .and_then(|r| r[metric].as_bool());
            let after = arms
                .get(variant)
                .copied()
                .flatten()
                .and_then(|r| r[metric].as_bool());
            match (before, after) {
                (Some(false), Some(true)) => gain += 1,
                (Some(true), Some(false)) => loss += 1,
                (Some(true), Some(true)) => both_pass += 1,
                (Some(false), Some(false)) => both_fail += 1,
                _ => unknown += 1,
            }
            // Keep the known arm when only one side is missing.
            lo += f64::from(after.unwrap_or(false)) - f64::from(before.unwrap_or(true));
            hi += f64::from(after.unwrap_or(true)) - f64::from(before.unwrap_or(false));
        }
        complete_cases += usize::from(lo == hi);
        lows.push(lo / replicates.len() as f64);
        highs.push(hi / replicates.len() as f64);
    }
    let cases = schedule.len();
    let lower = if cases == 0 {
        -1.
    } else {
        lows.iter().sum::<f64>() / cases as f64
    };
    let upper = if cases == 0 {
        1.
    } else {
        highs.iter().sum::<f64>() / cases as f64
    };
    let delta = (cases > 0 && unknown == 0).then_some(lower);
    let tail = (1. - policy.confidence) / (2. * comparisons as f64);
    let left = lower_bound(lows, tail);
    let right = -lower_bound(highs.into_iter().map(|x| -x).collect(), tail);
    let (recommendation, reason) = if complete_cases < policy.min_cases {
        (
            "inconclusive",
            "Too few cases have results for every paired replicate.",
        )
    } else if left > policy.min_gain {
        (
            "prefer_variant",
            "The lower confidence bound exceeds the required gain on the independent correctness checks.",
        )
    } else if right < -policy.min_gain {
        (
            "prefer_baseline",
            "The upper confidence bound shows a loss larger than the allowed margin on the independent correctness checks.",
        )
    } else {
        (
            "inconclusive",
            "The bounds do not establish a difference beyond the required margin.",
        )
    };
    json!({
        "baseline":baseline,"variant":variant,"gain":gain,"loss":loss,
        "both_pass":both_pass,"both_fail":both_fail,"unknown":unknown,
        "pairs":gain+loss+both_pass+both_fail+unknown,"cases":cases,"complete_cases":complete_cases,
        "delta":delta,"limits":{"lower":lower,"upper":upper},
        "confidence":{"level":policy.confidence,"comparisons":comparisons,
          "method":"bounded_betting_bonferroni","lower":left,"upper":right},
        "recommendation":recommendation,"reason":reason
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(id: usize, rep: usize, a: bool, b: bool) -> [Value; 2] {
        [("A", a), ("B", b)].map(|(variant, passed)| {
            json!({"id":id.to_string(), "replicate":rep, "variant":variant, "sent":true, "usable":true, "accepted":true, "passed":passed,"correct":passed})
        })
    }

    fn result(rows: &[Value]) -> Value {
        compare(rows, &["A".into(), "B".into()], &Policy::default())[0].take()
    }

    #[test]
    fn clusters_repeats_and_weights_cases_equally() {
        let mut rows: Vec<_> = (0..100).flat_map(|i| pair(0, i, false, true)).collect();
        let one = result(&rows);
        assert_eq!(one["cases"], 1);
        assert_eq!(one["gain"], 100);
        assert_eq!(one["recommendation"], "inconclusive");
        assert_eq!(
            one["confidence"],
            result(&pair(0, 0, false, true))["confidence"]
        );
        rows.extend(pair(1, 0, true, false));
        rows.reverse();
        let two = result(&rows);
        assert_eq!(two["delta"], 0.0);
        assert_eq!(two["loss"], 1);
    }

    #[test]
    fn incomplete_pairs_use_both_compatible_outcomes() {
        let mut rows = pair(0, 0, true, true).to_vec();
        rows[1]["sent"] = json!(false);
        rows.extend(pair(1, 0, false, false));
        rows[2]["passed"] = Value::Null;
        rows.extend(pair(2, 0, false, true));
        rows[4]["usable"] = json!(false);
        rows.push(pair(3, 0, false, true)[0].clone());
        let r = result(&rows);
        assert_eq!(r["pairs"], 4);
        assert_eq!(r["unknown"], 3);
        assert_eq!(r["complete_cases"], 1);
        assert_eq!(r["gain"], 1);
        assert_eq!(r["limits"], json!({"lower":-0.25,"upper":0.5}));
        assert!(r["delta"].is_null());
        assert_eq!(r["recommendation"], "inconclusive");
    }

    #[test]
    fn simultaneous_bounds_widen_and_practical_margin_matters() {
        let rows: Vec<_> = (0..40).flat_map(|i| pair(i, 0, false, true)).collect();
        let variants = ["A".into(), "B".into(), "C".into()];
        let r = result(&rows);
        let many = compare(&rows, &variants, &Policy::default());
        assert_eq!(r["recommendation"], "prefer_variant");
        let lower = r["confidence"]["lower"].as_f64().unwrap();
        assert!((lower - 0.74568958).abs() < 1e-7);
        assert_eq!(many[0]["confidence"]["comparisons"], 2);
        assert!(many[0]["confidence"]["lower"].as_f64() < r["confidence"]["lower"].as_f64());
        assert_eq!(many[1]["recommendation"], "inconclusive");
        let reverse = compare(&rows, &["B".into(), "A".into()], &Policy::default());
        assert_eq!(reverse[0]["recommendation"], "prefer_baseline");
        let strict = Policy {
            min_gain: 0.99,
            ..Policy::default()
        };
        assert_eq!(
            compare(&rows, &variants, &strict)[0]["recommendation"],
            "inconclusive"
        );
    }

    #[test]
    fn zero_effect_and_no_evidence_do_not_collapse_uncertainty() {
        let rows: Vec<_> = (0..40).flat_map(|i| pair(i, 0, true, true)).collect();
        let r = result(&rows);
        assert!(r["confidence"]["lower"].as_f64().unwrap() < 0.0);
        assert!(r["confidence"]["upper"].as_f64().unwrap() > 0.0);
        assert_eq!(r["both_pass"], 40);
        assert_eq!(r["recommendation"], "inconclusive");
        assert_eq!(result(&[])["recommendation"], "inconclusive");
        assert!(result(&[])["delta"].is_null());
    }

    #[test]
    fn exact_tail_coverage_on_binary_case_scores() {
        // Enumerate the binomial probabilities of 0..16 gains, all others losses.
        let bounds: Vec<_> = (0..=16)
            .map(|wins| {
                let scores = (0..16).map(|i| if i < wins { 1. } else { -1. }).collect();
                lower_bound(scores, 0.025)
            })
            .collect();
        assert!(bounds.windows(2).all(|b| b[0] <= b[1]));
        assert!(bounds[16] > 0.3);
        for step in 0..=100 {
            let p = step as f64 / 100.;
            let mut probability = 0.;
            let mut coefficient = 1.;
            for (k, &bound) in bounds.iter().enumerate() {
                if bound > 2. * p - 1. {
                    probability += coefficient * p.powi(k as i32) * (1. - p).powi(16 - k as i32);
                }
                coefficient *= (16 - k) as f64 / (k + 1) as f64;
            }
            assert!(probability <= 0.025, "wrong lower tail at p={p}");
        }
    }

    #[test]
    fn identical_schema_guard_preserves_diagnostics_and_detects_key_order() {
        let mut tasks = vec![];
        for id in 0..40 {
            for (variant, passed) in [("A", false), ("B", true), ("C", true)] {
                let mut task = pair(id, 0, passed, passed)[0].clone();
                task["variant"] = json!(variant);
                task["schema"] = json!({"properties":{"a":{},"b":{}}});
                tasks.push(task);
            }
        }
        tasks.last_mut().unwrap()["schema"] = json!({"properties":{"b":{},"a":{}}});
        tasks.reverse();
        let mut r = compare(
            &tasks,
            &["A".into(), "B".into(), "C".into()],
            &Policy::default(),
        );
        assert_eq!(r[0]["recommendation"], "prefer_variant");
        let before = r.clone();
        suppress_identical(&mut r, &tasks);
        assert_eq!(r[0]["recommendation"], "inconclusive");
        assert_eq!(r[0]["reason"], "identical_schemas");
        assert_eq!(r[0]["gain"], 40);
        assert_eq!(r[0]["confidence"], before[0]["confidence"]);
        assert_eq!(r[1], before[1]);
        let mut reversed = compare(&tasks, &["B".into(), "A".into()], &Policy::default());
        assert_eq!(reversed[0]["recommendation"], "prefer_baseline");
        suppress_identical(&mut reversed, &tasks);
        assert_eq!(reversed[0]["recommendation"], "inconclusive");
    }

    #[test]
    fn rejects_invalid_policy_and_unknown_fields() {
        assert!(serde_json::from_value::<Policy>(json!({"alpha":1})).is_err());
        for invalid in [
            json!({"confidence":1}),
            json!({"confidence":0}),
            json!({"min_cases":0}),
            json!({"min_gain":-0.01}),
            json!({"min_gain":1.01}),
        ] {
            assert!(
                serde_json::from_value::<Policy>(invalid)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
    }
}
