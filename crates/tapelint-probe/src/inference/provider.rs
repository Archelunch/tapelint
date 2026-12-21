use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use url::{Host, Url};

#[derive(Deserialize, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Local,
    Openai,
    Compatible,
    Openrouter,
    Anthropic,
    Gemini,
}

use Kind::*;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Provider {
    pub kind: Kind,
    pub model: String,
    pub expected_model: Option<String>,
    pub base_url: Option<String>,
    auth: Option<String>,
    #[serde(default = "default_tokens")]
    pub max_tokens: u32,
    temperature: Option<f64>,
    pub effort: Option<String>,
    #[serde(default)]
    params: Map<String, Value>,
    pub provider: Option<String>,
    pub provider_name: Option<String>,
    pub reserve_micros: Option<u64>,
    pub stop_micros: Option<u64>,
    pub price_expires: Option<u64>,
}

fn default_tokens() -> u32 {
    1024
}

fn endpoint(base: &str, local: bool) -> Result<(), String> {
    let u = Url::parse(base).map_err(|_| "invalid base_url")?;
    let host_ok = match u.host() {
        Some(Host::Ipv4(ip)) if local => ip.is_loopback(),
        Some(Host::Ipv6(ip)) if local => ip.is_loopback(),
        Some(Host::Ipv4(ip)) => {
            !ip.is_loopback()
                && !ip.is_unspecified()
                && !ip.is_link_local()
                && !ip.is_multicast()
                && !ip.is_broadcast()
        }
        Some(Host::Ipv6(ip)) => {
            !ip.is_loopback()
                && !ip.is_unspecified()
                && !ip.is_unicast_link_local()
                && !ip.is_multicast()
                && ip.to_ipv4_mapped().is_none()
        }
        Some(Host::Domain(domain)) => {
            !local
                && domain.contains('.')
                && !domain.ends_with('.')
                && !domain.ends_with(".localhost")
        }
        None => false,
    };
    if !host_ok
        || !(u.scheme() == "https" || local && u.scheme() == "http")
        || u.as_str() != base
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || !u
            .path()
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"/._-".contains(&x))
        || base.len() > 512
    {
        return Err("expected a canonical numeric loopback URL or custom HTTPS hostname without credentials, query or fragment".into());
    }
    Ok(())
}

fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 192
        && !s.starts_with("sk-")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_:./".contains(&b))
}

impl Provider {
    pub fn read(value: &Value) -> Result<Self, String> {
        let c: Self =
            serde_json::from_value(value.clone()).map_err(|_| "invalid provider fields")?;
        if !slug(&c.model)
            || c.expected_model.as_deref().is_some_and(|m| !slug(m))
            || c.kind == Gemini && c.model.contains(['/', ':'])
            || !(1..=65536).contains(&c.max_tokens)
            || c.temperature
                .is_some_and(|v| !(0.0..=if c.kind == Anthropic { 1.0 } else { 2.0 }).contains(&v))
        {
            return Err("invalid model, temperature or max_tokens".into());
        }
        if let Some(auth) = c.auth.as_deref()
            && (c.kind != Compatible || auth != "none")
        {
            return Err("only compatible profiles accept auth set to none".into());
        }
        match (c.kind, c.base_url.as_deref()) {
            (Local | Compatible, Some(base)) => endpoint(base, c.kind == Local)?,
            (Local | Compatible, None) => {
                return Err("local and compatible require base_url".into());
            }
            (_, Some(_)) => {
                return Err("base_url is only supported for local and compatible".into());
            }
            _ => {}
        }
        match (c.kind, c.provider.as_deref(), c.provider_name.as_deref()) {
            (Openrouter, Some(tag), Some(name))
                if slug(tag)
                    && !name.is_empty()
                    && name.len() <= 192
                    && name.trim() == name
                    && !name.chars().any(char::is_control) => {}
            (Openrouter, ..) => {
                return Err("OpenRouter requires provider tag and provider_name".into());
            }
            (_, None, None) => {}
            _ => return Err("provider pinning is exclusive to OpenRouter".into()),
        }
        if let Some(e) = c.effort.as_deref() {
            let ok = match e {
                "default" | "low" | "medium" | "high" => true,
                "none" => !matches!(c.kind, Anthropic | Gemini),
                "minimal" => c.kind != Anthropic,
                "xhigh" => c.kind != Gemini,
                "max" => !matches!(c.kind, Gemini | Openai),
                _ => false,
            };
            if !ok {
                return Err("unsupported reasoning effort".into());
            }
        }
        for (k, v) in &c.params {
            let supported = match k.as_str() {
                "seed" => {
                    c.kind != Anthropic && v.as_i64().is_some_and(|n| i32::try_from(n).is_ok())
                }
                "top_p" => v.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)),
                "top_k" => {
                    c.kind != Openai && v.as_u64().is_some_and(|n| (1..=100000).contains(&n))
                }
                "frequency_penalty" | "presence_penalty" => {
                    c.kind != Anthropic && v.as_f64().is_some_and(|n| (-2.0..=2.0).contains(&n))
                }
                "min_p" | "typical_p" | "repetition_penalty" => {
                    matches!(c.kind, Local | Compatible | Openrouter)
                        && v.as_f64().is_some_and(|n| {
                            if k == "repetition_penalty" {
                                n > 0.0 && n <= 2.0
                            } else {
                                (0.0..=1.0).contains(&n)
                            }
                        })
                }
                _ => false,
            };
            if !supported {
                return Err("invalid or unsupported generation parameter".into());
            }
        }
        if c.kind == Local
            && (c.reserve_micros.is_some() || c.stop_micros.is_some() || c.price_expires.is_some())
        {
            return Err("price fields are only for hosted routes".into());
        }
        Ok(c)
    }

    pub fn destination(&self) -> String {
        match self.kind {
            Local | Compatible => format!(
                "{}/chat/completions",
                self.base_url.as_ref().unwrap().trim_end_matches('/')
            ),
            Openai => "https://api.openai.com/v1/chat/completions".into(),
            Openrouter => "https://openrouter.ai/api/v1/chat/completions".into(),
            Anthropic => "https://api.anthropic.com/v1/messages".into(),
            Gemini => format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
                self.model
            ),
        }
    }
    pub fn key_name(&self) -> Option<&'static str> {
        Some(match self.kind {
            Local => return None,
            Compatible if self.auth.is_some() => return None,
            Compatible => "TAPELINT_COMPATIBLE_API_KEY",
            Openai => "OPENAI_API_KEY",
            Openrouter => "OPENROUTER_API_KEY",
            Anthropic => "ANTHROPIC_API_KEY",
            Gemini => "GEMINI_API_KEY",
        })
    }
    pub fn key(&self) -> Result<Option<String>, String> {
        self.credential(|name| std::env::var(name).ok())
    }
    pub(super) fn credential(
        &self,
        read: impl Fn(&str) -> Option<String>,
    ) -> Result<Option<String>, String> {
        if self.kind == Compatible && read("TAPELINT_COMPATIBLE_BASE_URL") != self.base_url {
            return Err("bind TAPELINT_COMPATIBLE_BASE_URL to the exact reviewed base_url".into());
        }
        let Some(name) = self.key_name() else {
            return Ok(None);
        };
        let key = read(name)
            .filter(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or_else(|| format!("missing or invalid {name}"))?;
        Ok(Some(key))
    }
    pub fn post(&self, client: &Client, body: &Value, key: Option<&str>) -> RequestBuilder {
        let req = client.post(self.destination()).json(body);
        match (self.kind, key) {
            (Local, _) | (_, None) => req,
            (Anthropic, Some(k)) => req
                .header("anthropic-version", "2023-06-01")
                .header("x-api-key", k),
            (Gemini, Some(k)) => req.header("x-goog-api-key", k),
            (_, Some(k)) => req.bearer_auth(k),
        }
    }
    pub fn body(&self, prompt: &str, schema: &Value) -> Value {
        let mut args = self.params.clone();
        if let Some(t) = self.temperature {
            args.insert("temperature".into(), json!(t));
        }
        let effort = self.effort.as_deref().filter(|e| *e != "default");
        if self.kind == Gemini {
            for (old, new) in [
                ("top_p", "topP"),
                ("top_k", "topK"),
                ("presence_penalty", "presencePenalty"),
                ("frequency_penalty", "frequencyPenalty"),
            ] {
                if let Some(v) = args.shift_remove(old) {
                    args.insert(new.into(), v);
                }
            }
            let mut generation = Value::Object(args);
            generation["responseMimeType"] = json!("application/json");
            generation["responseJsonSchema"] = schema.clone();
            generation["maxOutputTokens"] = json!(self.max_tokens);
            if let Some(e) = effort {
                generation["thinkingConfig"] = json!({"thinkingLevel":e.to_uppercase()});
            }
            return json!({"contents":[{"role":"user","parts":[{"text":prompt}]}],"generationConfig":generation});
        }
        let mut body = Value::Object(args);
        body["model"] = json!(self.model);
        body["messages"] = json!([{"role":"user","content":prompt}]);
        body[if self.kind == Openai {
            "max_completion_tokens"
        } else {
            "max_tokens"
        }] = json!(self.max_tokens);
        if self.kind == Anthropic {
            body["output_config"] = json!({"format":{"type":"json_schema","schema":schema}});
            if let Some(e) = effort {
                body["output_config"]["effort"] = json!(e);
            }
        } else {
            body["response_format"] = json!({"type":"json_schema","json_schema":{"name":"record","strict":true,"schema":schema}});
            if self.kind == Openrouter {
                body["provider"] = json!({"only":[self.provider],"order":[self.provider],"allow_fallbacks":false,"require_parameters":true});
                if let Some(e) = effort {
                    body["reasoning"] = json!({"effort":e,"exclude":true});
                }
            } else if let Some(e) = effort {
                body["reasoning_effort"] = json!(e);
            }
        }
        body
    }
}
