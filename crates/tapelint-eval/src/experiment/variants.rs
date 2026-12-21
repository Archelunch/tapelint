use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Variant {
    Builtin(String),
    Custom(Custom),
}
#[derive(Deserialize)]
pub(super) struct Custom {
    name: String,
    #[serde(default)]
    path: String,
    #[serde(flatten)]
    transform: Transform,
}
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Transform {
    Order { order: Vec<String> },
    Mode { mode: String },
    Replace { schema: Value },
}
impl Variant {
    pub fn name(&self) -> &str {
        match self {
            Self::Builtin(name) => name,
            Self::Custom(c) => &c.name,
        }
    }
    pub fn apply(&self, schema: &Value, answers: &[String]) -> Result<Value, String> {
        let mut result = schema.clone();
        let (path, mode, explicit) = match self {
            Self::Builtin(mode) => ("", mode.as_str(), None),
            Self::Custom(c) => match &c.transform {
                Transform::Replace { schema } => {
                    *result
                        .pointer_mut(&c.path)
                        .ok_or("variant schema path missing")? = schema.clone();
                    return Ok(result);
                }
                Transform::Mode { mode } => (c.path.as_str(), mode.as_str(), None),
                Transform::Order { order } => (c.path.as_str(), "explicit", Some(order)),
            },
        };
        if mode == "original" && path.is_empty() {
            return Ok(result);
        }
        let props = result
            .pointer_mut(path)
            .and_then(|v| v.get_mut("properties"))
            .and_then(Value::as_object_mut)
            .filter(|m| !m.is_empty())
            .ok_or("order variants require an object schema with properties at path")?;
        let mut keys: Vec<_> = props.keys().cloned().collect();
        match mode {
            "alphabetical" => keys.sort(),
            "reverse" => keys.reverse(),
            "answer_first" | "inputs_first" => {
                if answers.is_empty() || answers.iter().any(|k| !props.contains_key(k)) {
                    return Err("supply answer_fields for this schema".into());
                }
                keys.sort_by_key(|k| answers.contains(k) == (mode == "inputs_first"));
            }
            "explicit" if explicit.is_some() => {
                let order = explicit.unwrap();
                if order.len() != keys.len()
                    || order.iter().collect::<HashSet<_>>().len() != keys.len()
                    || order.iter().any(|k| !props.contains_key(k))
                {
                    return Err("order must list each property exactly once".into());
                }
                keys = order.clone();
            }
            _ => return Err("unknown variant".into()),
        }
        let mut old = std::mem::take(props);
        for key in keys {
            let val = old.swap_remove(&key).unwrap();
            props.insert(key, val);
        }
        Ok(result)
    }
}
