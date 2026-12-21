//! Measure schema preparation and evaluation separately on the same input.
use std::{hint::black_box, io::Read, time::Instant};
use tapelint_eval::Evaluator;

fn main() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    for reuse in [false, true] {
        let mut evaluator = Evaluator::default();
        let start = Instant::now();
        for _ in 0..10000 {
            if !reuse {
                evaluator = Evaluator::default()
            }
            let report = evaluator.evaluate(&input).unwrap();
            black_box(serde_json::to_string(&report).unwrap());
        }
        println!(
            "{} {}",
            if reuse { "cached" } else { "fresh" },
            start.elapsed().as_nanos() / 10000
        );
    }
}
