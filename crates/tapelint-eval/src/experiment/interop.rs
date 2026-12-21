use crate::{Record, experiment::Experiment};
use serde_json::{Value, json};
use std::collections::HashMap;

fn input_ref(task: &Value) -> String {
    super::fingerprint(&json!(["input-v1", task["input"], task["prompt"]]))
}

impl Experiment {
    /// Bind every attempt to its original task before exporting for Study replay.
    pub fn study_records(&self, receipts: &Value, variant: Option<&str>) -> Result<Value, String> {
        let mut rows = Vec::new();
        for (slot, mut row) in self.records(receipts)?.into_iter().enumerate() {
            if variant.is_some_and(|name| name != row.attempt.variant) {
                continue;
            }
            row.case.input_ref = Some(input_ref(&self.tasks[slot]));
            row.attempt.task_key = self.tasks[slot]["key"].as_str().map(str::to_owned);
            rows.push(json!(row));
        }
        if rows.is_empty() {
            return Err("unknown experiment variant".into());
        }
        Ok(Value::Array(rows))
    }

    /// Only bound study records can be scored against an experiment. Never infer
    /// a prompt or replicate from the order of lines in a file.
    pub fn receipts(&self, rows: &Value) -> Result<Value, String> {
        let rows = rows.as_array().ok_or("expected an array of records")?;
        if rows.first().is_none_or(|r| r.get("case").is_none()) {
            return Ok(Value::Array(rows.clone()));
        }
        let mut slots: HashMap<_, _> = self
            .tasks
            .iter()
            .enumerate()
            .map(|(i, task)| (task["key"].as_str().unwrap(), i))
            .collect();
        let mut result = Vec::new();
        for row in rows {
            let mut record = Record::read(&row.to_string())?;
            let key = record
                .attempt
                .task_key
                .take()
                .ok_or("missing experiment task key")?;
            let slot = slots
                .remove(key.as_str())
                .ok_or("duplicate or unknown experiment task key")?;
            if record.case.input_ref.take() != Some(input_ref(&self.tasks[slot])) {
                return Err("input does not match frozen task".into());
            }
            let supplied = json!(record.case).to_string();
            let frozen = json!(self.cases[slot]).to_string();
            if supplied != frozen
                || self.tasks[slot]["variant"] != record.attempt.variant
                || self.tasks[slot]["replicate"] != record.attempt.replicate
                || record.attempt.index != 0
            {
                return Err(
                    "record does not match frozen task, use Study replay for retries".into(),
                );
            }
            let a = record.attempt;
            if a.transport.as_deref() == Some("skipped") {
                let expected = crate::Attempt {
                    variant: a.variant.clone(),
                    replicate: a.replicate,
                    transport: a.transport.clone(),
                    ..Default::default()
                };
                if json!(a) != json!(expected) {
                    return Err("skipped slot contains attempt evidence".into());
                }
            } else {
                result.push(json!({"slot":slot,"key":key,"attempt":a}));
            }
        }
        Ok(Value::Array(result))
    }
}
