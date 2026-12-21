use std::net::IpAddr;
use std::time::Duration;

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use url::Url;

use crate::{ProbeConfig, ProbeError};

/// Returns true if the URL points to loopback, private, link-local, or `.local` hosts.
pub(crate) fn is_local_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_lower = host.trim().trim_matches(['[', ']']).to_ascii_lowercase();
    if host_lower == "localhost" || host_lower.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            IpAddr::V6(v6) => {
                v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local()
            }
        };
    }
    false
}

/// Returns true for OpenAI first-party API hosts that require `max_completion_tokens`.
pub(crate) fn uses_max_completion_tokens(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.trim().to_ascii_lowercase();
    lower == "api.openai.com" || lower.ends_with(".openai.com")
}

/// Build the `/chat/completions` URL and validate base config fields.
pub(crate) fn chat_completions_url(config: &ProbeConfig) -> Result<String, ProbeError> {
    if config.base_url.trim().is_empty() {
        return Err(ProbeError::InvalidConfig(
            "base_url must not be empty".to_string(),
        ));
    }
    if config.model.trim().is_empty() {
        return Err(ProbeError::InvalidConfig(
            "model must not be empty".to_string(),
        ));
    }
    if config.reps == 0 {
        return Err(ProbeError::InvalidConfig("reps must be >= 1".to_string()));
    }
    if config.max_tokens == 0
        || config.extra_body.as_ref().is_some_and(|body| {
            body.contains_key("max_tokens")
                || body.contains_key("max_completion_tokens")
                || [
                    "model",
                    "messages",
                    "response_format",
                    "tools",
                    "stream",
                    "n",
                ]
                .iter()
                .any(|k| body.contains_key(*k))
        })
    {
        return Err(ProbeError::InvalidConfig(
            "use positive max_tokens and do not override reserved request fields in extra_body"
                .into(),
        ));
    }
    let endpoint = format!("{}/chat/completions", config.base_url.trim_end_matches('/'));
    let parsed = Url::parse(&endpoint)
        .map_err(|e| ProbeError::InvalidConfig(format!("invalid base_url: {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ProbeError::InvalidConfig(format!(
            "unsupported URL scheme '{}'; expected http or https",
            parsed.scheme()
        )));
    }
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(ProbeError::InvalidConfig(
            "base_url must not include credentials, query or fragment".into(),
        ));
    }
    Ok(endpoint)
}

/// Build a reqwest client with timeout and local-bypass proxy behavior.
///
/// SECURITY: Never embeds or logs `api_key` in error messages.
pub(crate) fn build_http_client(
    endpoint: &str,
    config: &ProbeConfig,
) -> Result<reqwest::Client, ProbeError> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    let auth_value =
        HeaderValue::from_str(&format!("Bearer {}", config.api_key)).map_err(|_| {
            ProbeError::InvalidConfig(
                "api_key contains invalid HTTP header characters (value redacted)".to_string(),
            )
        })?;
    headers.insert(AUTHORIZATION, auth_value);

    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .default_headers(headers)
        .timeout(Duration::from_secs(config.timeout_secs.max(1)));

    if is_local_url(endpoint) {
        builder = builder.no_proxy();
    }

    builder
        .build()
        .map_err(|e| ProbeError::Http(format!("failed to initialize HTTP client: {e}")))
}

/// Parsed subset of an OpenAI-compatible chat completion response.
#[derive(Debug, Clone)]
pub(crate) struct CompletionResponse {
    pub content: Option<String>,
    pub content_state: Option<&'static str>,
    pub finish_reason: Option<String>,
    pub provider: Option<String>,
    pub completion_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
}

/// Send one chat-completion request and extract wire fields without logging credentials.
pub(crate) async fn post_chat_completion(
    client: &reqwest::Client,
    endpoint: &str,
    body: &serde_json::Value,
) -> Result<CompletionResponse, String> {
    let response = client
        .post(endpoint)
        .json(body)
        .send()
        .await
        .map_err(|e| format!("request failed: {}", e.without_url()))?;

    let status = response.status();
    let header_provider = response
        .headers()
        .get("x-openrouter-provider")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    if !status.is_success() {
        // Gateways can echo credentials or request content in error bodies.
        return Err(format!("HTTP {}", status.as_u16()));
    }

    let raw_body = response
        .text()
        .await
        .map_err(|e| format!("failed reading response body: {}", e.without_url()))?;

    let data: serde_json::Value = serde_json::from_str(&raw_body)
        .map_err(|e| format!("invalid JSON envelope from endpoint: {e}"))?;

    let choice = data
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .ok_or_else(|| "response JSON missing choices[0]".to_string())?;

    let msg = &choice["message"];
    let content_state = if msg["refusal"].as_str().is_some_and(|s| !s.is_empty())
        || choice["finish_reason"] == "content_filter"
    {
        Some("refused")
    } else if !msg.is_object() || (!msg["content"].is_null() && !msg["content"].is_string()) {
        Some("unsupported")
    } else {
        crate::doctor::content_state(msg)
    };
    let content = choice
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let finish_reason = choice
        .get("finish_reason")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let body_provider = data
        .get("provider")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string());

    let usage = data.get("usage");
    let completion_tokens = usage
        .and_then(|u| u.get("completion_tokens"))
        .and_then(|v| v.as_u64());
    let reasoning_tokens = usage
        .and_then(|u| {
            u.get("completion_tokens_details")
                .and_then(|d| d.get("reasoning_tokens"))
                .or_else(|| u.get("reasoning_tokens"))
        })
        .and_then(|v| v.as_u64());

    Ok(CompletionResponse {
        content_state,
        content,
        finish_reason,
        provider: body_provider.or(header_provider),
        completion_tokens,
        reasoning_tokens,
    })
}

/// Round a rate to 4 decimal places for clean JSON reports.
pub(crate) fn round4(val: f64) -> f64 {
    (val * 10_000.0).round() / 10_000.0
}

/// Compare reported usage to the actual requested cap. Missing usage is unknown.
pub(crate) fn overshoot(tokens: Option<u64>, cap: u32) -> Option<String> {
    tokens
        .filter(|&n| n > u64::from(cap))
        .map(|n| format!("completion_tokens ({n}) exceeded requested max_tokens ({cap})"))
}
