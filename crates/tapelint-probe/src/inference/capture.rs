use super::provider::Kind;
use serde_json::{Value, json};

/// Extract a single text reply and token evidence from an HTTP 200 JSON envelope.
/// Only the visible answer and selected receipt fields are retained. Treat them as private.
pub fn capture(kind: &str, body: &Value) -> Result<Value, String> {
    if kind == "responses" {
        return responses(body).map_err(String::from);
    }
    let k: Kind = serde_json::from_value(json!(kind)).map_err(|_| "unsupported provider kind")?;
    extract(k, body).map_err(String::from)
}

// This is a receipt format, not a dispatch route. Never join multiple messages
// or retain reasoning, refusal text or tool arguments as the assistant answer.
fn responses(body: &Value) -> Result<Value, &'static str> {
    if !body["error"].is_null() {
        return Err("provider error");
    }
    let mut finish = match (
        body["status"].as_str(),
        body["incomplete_details"]["reason"].as_str(),
    ) {
        (Some("completed"), None) => "stop",
        (Some("incomplete"), Some("max_output_tokens")) => "length",
        (Some("incomplete"), Some("content_filter")) => "content_filter",
        _ => return Err("unsupported or missing response status"),
    };
    let mut raw = None;
    let mut message = false;
    for item in body["output"].as_array().ok_or("missing response output")? {
        if item["type"] == "reasoning" {
            continue;
        }
        if message || item["type"] != "message" || item["role"] != "assistant" {
            return Err("expected at most one assistant message");
        }
        message = true;
        if finish != "stop" && item["content"].as_array().is_some_and(Vec::is_empty) {
            continue;
        }
        let block = one(&item["content"])?;
        match block["type"].as_str() {
            Some("output_text") => raw = Some(block["text"].as_str().ok_or("invalid text")?),
            Some("refusal") => finish = "content_filter",
            _ => return Err("unsupported response block"),
        }
    }
    let transport = match (finish, raw) {
        ("content_filter", _) => "refused",
        ("stop", None) => "missing_content",
        _ => "ok",
    };
    let usage = &body["usage"];
    Ok(json!({
        "raw":raw,"content_state":raw.is_none().then_some("absent"),
        "http":200,"transport":transport,"finish":finish,
        "reported_model":body["model"].as_str(),"provider":body["provider"].as_str(),
        "cost":usage["cost"].as_f64().filter(|v| tapelint_eval::audit::micros(*v).is_ok()),
        "input_tokens":usage["input_tokens"].as_u64(),
        "output_tokens":usage["output_tokens"].as_u64(),
        "reasoning_tokens":usage["output_tokens_details"]["reasoning_tokens"].as_u64()
    }))
}

fn one(array: &Value) -> Result<&Value, &'static str> {
    match array.as_array().map(Vec::as_slice) {
        Some([item]) if item.is_object() => Ok(item),
        _ => Err("expected exactly one response"),
    }
}

fn visible(parts: &Value, gemini: bool) -> Result<Option<&str>, &'static str> {
    let mut answer = None;
    if parts.is_null() {
        return Ok(None);
    }
    for part in parts.as_array().ok_or("invalid content blocks")? {
        let hidden = if gemini {
            part["thought"] == true
        } else {
            matches!(
                part["type"].as_str(),
                Some("thinking" | "redacted_thinking")
            )
        };
        if hidden {
            continue;
        }
        if !gemini && part["type"] != "text" || answer.is_some() {
            return Err("expected a single visible text block");
        }
        answer = Some(part["text"].as_str().ok_or("unsupported content block")?);
    }
    Ok(answer)
}

pub(super) fn extract(kind: Kind, body: &Value) -> Result<Value, &'static str> {
    if !body.is_object() || !body["error"].is_null() {
        return Err("provider error");
    }
    let u = &body["usage"];
    let (raw, state, finish, reported, input, output, reasoning, refused) = match kind {
        Kind::Anthropic => {
            let raw = visible(&body["content"], false)?;
            let finish = body["stop_reason"].as_str();
            (
                raw,
                crate::doctor::content_state(body),
                finish,
                &body["model"],
                u["input_tokens"].as_u64(),
                u["output_tokens"].as_u64(),
                None,
                finish == Some("refusal"),
            )
        }
        Kind::Gemini => {
            let usage = &body["usageMetadata"];
            let blocked = body["promptFeedback"]["blockReason"].is_string();
            let result = if blocked {
                &Value::Null
            } else {
                one(&body["candidates"])?
            };
            let stop = result["finishReason"].as_str();
            let raw = visible(&result["content"]["parts"], true)?;
            let thoughts = usage["thoughtsTokenCount"].as_u64();
            let output = usage["candidatesTokenCount"]
                .as_u64()
                .and_then(|t| t.checked_add(thoughts.unwrap_or(0)));
            let refused = blocked
                || matches!(
                    stop,
                    Some(
                        "SAFETY"
                            | "RECITATION"
                            | "BLOCKLIST"
                            | "PROHIBITED_CONTENT"
                            | "SPII"
                            | "IMAGE_SAFETY"
                    )
                );
            (
                raw,
                crate::doctor::content_state(result),
                stop,
                &body["modelVersion"],
                usage["promptTokenCount"].as_u64(),
                output,
                thoughts,
                refused,
            )
        }
        _ => {
            let choice = one(&body["choices"])?;
            let msg = &choice["message"];
            let finish = choice["finish_reason"].as_str();
            let refused = finish == Some("content_filter")
                || msg["refusal"].as_str().is_some_and(|v| !v.is_empty());
            if !choice["error"].is_null()
                || !msg.is_object() && !refused
                || !msg["tool_calls"].is_null()
                || !msg["function_call"].is_null()
                || !msg["content"].is_null() && !msg["content"].is_string()
            {
                return Err("expected a single text completion");
            }
            let reasoning = u["completion_tokens_details"]["reasoning_tokens"]
                .as_u64()
                .or_else(|| u["reasoning_tokens"].as_u64());
            (
                msg["content"].as_str(),
                crate::doctor::content_state(msg),
                finish,
                &body["model"],
                u["prompt_tokens"].as_u64(),
                u["completion_tokens"].as_u64(),
                reasoning,
                refused,
            )
        }
    };
    let normalized = match (kind, finish) {
        (_, _) if refused => "content_filter",
        (Kind::Gemini, Some("STOP")) | (Kind::Anthropic, Some("end_turn")) => "stop",
        (Kind::Gemini, Some("MAX_TOKENS")) | (Kind::Anthropic, Some("max_tokens")) => "length",
        (Kind::Gemini | Kind::Anthropic, _) => return Err("unsupported or missing finish reason"),
        (_, Some(s @ ("stop" | "length"))) => s,
        _ => return Err("unsupported or missing finish reason"),
    };
    let transport = if refused {
        "refused"
    } else if raw.is_none() && normalized == "stop" {
        "missing_content"
    } else {
        "ok"
    };
    let cost = u["cost"]
        .as_f64()
        .filter(|v| tapelint_eval::audit::micros(*v).is_ok());
    Ok(json!({
        "raw":raw,"content_state":state,"http":200,"transport":transport,"finish":normalized,
        "reported_model":reported.as_str(),"provider":body["provider"].as_str(),
        "cost":cost,"input_tokens":input,"output_tokens":output,"reasoning_tokens":reasoning
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responses_capture_preserves_only_one_visible_text() {
        let raw = r#"{ "n":1, "n":2 }"#;
        let mut body = json!({
            "status":"completed", "usage":{"input_tokens":2,"output_tokens":15,
                "output_tokens_details":{"reasoning_tokens":10}},
            "output":[{"type":"reasoning","summary":"private"},
                {"type":"message","role":"assistant","content":[{"type":"output_text","text":raw}]}]
        });
        let row = capture("responses", &body).unwrap();
        assert_eq!(row["raw"], raw);
        assert_eq!(row["reasoning_tokens"], 10);
        assert!(!row.to_string().contains("private"));
        body["output"][1]["content"] = json!([{"type":"refusal","refusal":"private"}]);
        let refusal = capture("responses", &body).unwrap();
        assert_eq!(refusal["transport"], "refused");
        assert!(!refusal.to_string().contains("private"));
        body["output"][1]["type"] = json!("function_call");
        assert!(capture("responses", &body).is_err());
        body["output"] = json!([]);
        body["status"] = json!("incomplete");
        body["incomplete_details"] = json!({"reason":"max_output_tokens"});
        let truncated = capture("responses", &body).unwrap();
        assert_eq!(truncated["finish"], "length");
        assert_eq!(truncated["content_state"], "absent");
    }
}
