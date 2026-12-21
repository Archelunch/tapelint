use crate::Attempt;
use serde::Serialize;
#[derive(Clone, Debug, Serialize)]
pub struct Diagnosis {
    pub symptom: &'static str,
    pub content_state: &'static str,
    pub possible_exhaustion: bool,
    pub visible_bytes: Option<usize>,
    pub over_limit: Option<bool>,
    pub over_cap: Option<bool>,
    pub over_cap_grace: Option<bool>,
    pub headroom: Option<u64>,
}
pub fn diagnose(a: &Attempt) -> Diagnosis {
    let headroom = a
        .output_tokens
        .zip(a.reasoning_tokens)
        .and_then(|(t, r)| t.checked_sub(r));
    let empty = a.raw.as_ref().is_some_and(|s| s.trim().is_empty());
    let reached = matches!((a.output_tokens,a.limit),(Some(t),Some(l)) if t>=l && l>0);
    let heavy = matches!((a.output_tokens,headroom),(Some(t),Some(h)) if h<=t/20);
    let symptom = match (a.transport.as_deref(), a.http, a.finish.as_deref()) {
        (_, Some(429), _) => "rate_limited",
        (Some("blocked"), _, _) => "blocked",
        (Some("refused"), _, _) | (_, _, Some("content_filter")) => "refused",
        (Some("timeout"), _, _) => "timeout",
        (Some("disconnected"), _, _) => "disconnected",
        (Some("skipped"), _, _) => "skipped",
        (_, Some(h), _) if !(200..300).contains(&h) => "http_error",
        (Some(s), _, _) if s != "ok" => "transport_error",
        _ if a.raw.is_none() => "missing_reply",
        (_, _, Some("length")) if empty && reached && heavy => "likely_exhaustion",
        (_, _, Some("length")) if empty => "empty_length",
        (_, _, Some("length")) => "length",
        _ if empty => "empty",
        (_, _, Some(s)) if s != "stop" => "unfinished",
        _ => "content",
    };
    let content_state = match (symptom, a.raw.as_ref(), a.content_state.as_deref()) {
        ("refused", _, _) => "refused",
        (_, None, Some("absent")) => "absent",
        (_, None, Some("null")) => "null",
        (_, None, _) => "unknown",
        _ if empty => "empty",
        _ if a.finish.as_deref() == Some("stop") => "complete",
        _ if a.finish.is_some() => "partial",
        _ => "text",
    };
    Diagnosis {
        symptom,
        content_state,
        possible_exhaustion: symptom == "missing_reply"
            && a.finish.as_deref() == Some("length")
            && reached
            && heavy,
        visible_bytes: a.raw.as_ref().map(String::len),
        headroom,
        over_limit: a.output_tokens.zip(a.limit).map(|(x, l)| x > l),
        over_cap: a.reasoning_tokens.zip(a.cap).map(|(x, l)| x > l),
        over_cap_grace: a
            .reasoning_tokens
            .zip(a.cap)
            .map(|(x, l)| x > l.saturating_add(32)),
    }
}
