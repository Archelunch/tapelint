use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use std::fmt;

// Reject duplicate keys before a JSON map can overwrite the earlier value.
struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Reader;
        impl<'de> Visitor<'de> for Reader {
            type Value = Unique;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("JSON with unique object keys")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Unique, M::Error> {
                let mut obj = serde_json::Map::new();
                while let Some((key, Unique(val))) = map.next_entry::<String, Unique>()? {
                    if obj.insert(key, val).is_some() {
                        return Err(de::Error::custom("duplicate key"));
                    }
                }
                Ok(Unique(Value::Object(obj)))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Unique, A::Error> {
                let mut items = Vec::new();
                while let Some(Unique(item)) = seq.next_element()? {
                    items.push(item)
                }
                Ok(Unique(Value::Array(items)))
            }
            fn visit_str<E>(self, v: &str) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_bool<E>(self, v: bool) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_unit<E>(self) -> Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
        }
        d.deserialize_any(Reader)
    }
}

// Compare integral decimals without converting a large integer to a rounded float.
pub(crate) fn integer(value: &Value) -> Option<i128> {
    let n = value.as_number()?;
    n.as_i64()
        .map(i128::from)
        .or_else(|| n.as_u64().map(i128::from))
        .or_else(|| n.as_f64()?.to_string().parse().ok())
}

pub(crate) fn equivalent(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            x == y
                || (x.is_f64() != y.is_f64()
                    && integer(a).zip(integer(b)).is_some_and(|(i, j)| i == j))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(l, r)| equivalent(l, r))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| equivalent(v, w)))
        }
        _ => a == b,
    }
}

pub(crate) fn changes(a: &Value, b: &Value, path: &str, diff: &mut Vec<String>) {
    let child = |key: &str| format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"));
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                if let Some(other) = y.get(k) {
                    changes(v, other, &child(k), diff)
                } else {
                    diff.push(child(k))
                }
            }
            for k in y.keys().filter(|k| !x.contains_key(*k)) {
                diff.push(child(k))
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            for i in 0..x.len().max(y.len()) {
                let next = child(&i.to_string());
                if let (Some(l), Some(r)) = (x.get(i), y.get(i)) {
                    changes(l, r, &next, diff)
                } else {
                    diff.push(next)
                }
            }
        }
        _ if !equivalent(a, b) => diff.push(path.to_owned()),
        _ => {}
    }
}
/// Parse untrusted JSON without overwriting duplicate keys or rounding oversized integers.
pub fn parse(text: &str) -> Result<Value, &'static str> {
    if text.len() > 4 * 1024 * 1024 {
        return Err("record too large");
    }
    let Unique(value) = serde_json::from_str(text).map_err(|e| {
        if e.to_string().starts_with("duplicate key") {
            "duplicate key"
        } else {
            "invalid JSON"
        }
    })?;
    let mut quoted = false;
    let mut escaped = false;
    let mut start = None;
    for (i, c) in text.bytes().chain(std::iter::once(b' ')).enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if quoted && c == b'\\' {
            escaped = true;
            continue;
        }
        if c == b'"' {
            quoted = !quoted
        }
        if quoted {
            continue;
        }
        if matches!(c, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
            start.get_or_insert(i);
        } else if let Some(j) = start.take() {
            let n = &text[j..i];
            if n.bytes().any(|b| b.is_ascii_digit()) && n.contains(['e', 'E', '.']) {
                let value = n.parse::<f64>().map_err(|_| "invalid decimal")?;
                if !value.is_finite() || decimal(n) != decimal(&value.to_string()) {
                    return Err("decimal precision loss");
                }
            }
            if !n.contains(['e', 'E', '.'])
                && n.parse::<u64>().is_err()
                && n.parse::<i64>().is_err()
            {
                return Err("integer out of range");
            }
        }
    }
    Ok(value)
}

// Compare normalized decimal digits before and after conversion to the JSON number type.
fn decimal(n: &str) -> (String, i64) {
    let (base, exp) = n.split_once(['e', 'E']).unwrap_or((n, "0"));
    let mut digits = base.trim_start_matches('-').replace('.', "");
    if digits.bytes().all(|b| b == b'0') {
        return (String::new(), 0);
    }
    let places = base.split_once('.').map_or(0, |(_, v)| v.len());
    let zeros = digits.len() - digits.trim_end_matches('0').len();
    digits.truncate(digits.len() - zeros);
    (
        digits.trim_start_matches('0').to_string(),
        exp.parse::<i64>()
            .unwrap_or(i64::MAX)
            .saturating_sub(places as i64)
            .saturating_add(zeros as i64),
    )
}
