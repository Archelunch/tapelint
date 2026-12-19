use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::{SchemaDocument, SchemaField};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BudgetTarget {
    Vllm,
    OpenRouter,
    LiteLLM,
    Dspy,
    Ax,
}

impl BudgetTarget {
    pub fn parse(raw: &str) -> Result<Self, BudgetError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "vllm" => Ok(Self::Vllm),
            "openrouter" => Ok(Self::OpenRouter),
            "litellm" => Ok(Self::LiteLLM),
            "dspy" => Ok(Self::Dspy),
            "ax" | "ax-llm" | "@ax-llm/ax" => Ok(Self::Ax),
            other => Err(BudgetError::UnknownTarget(other.to_string())),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vllm => "vllm",
            Self::OpenRouter => "openrouter",
            Self::LiteLLM => "litellm",
            Self::Dspy => "dspy",
            Self::Ax => "ax",
        }
    }
}

#[derive(Debug, Error)]
pub enum BudgetError {
    #[error("unknown budget target '{0}' (expected one of: vllm, openrouter, litellm, dspy, ax)")]
    UnknownTarget(String),
    #[error("max_tokens ({max_tokens}) must be greater than reserve_tokens ({reserve_tokens})")]
    InvalidBudget {
        max_tokens: u32,
        reserve_tokens: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetAdvice {
    pub target: BudgetTarget,
    pub max_tokens: u32,
    pub reserve_tokens: u32,
    pub reasoning_max_tokens: u32,
    pub estimated_schema_min_tokens: Option<u32>,
    pub warnings: Vec<String>,
    pub upstream_note: String,
    pub config_snippet: String,
}

fn estimate_fields_min_tokens(fields: &[SchemaField]) -> u32 {
    let mut tokens: u32 = 4; // `{` + `}` + commas
    for f in fields {
        // Key name + quotes + colon + minimal value tokens
        let key_tokens = (f.name.len() as u32).div_ceil(4).max(1) + 2;
        let val_tokens = if !f.children.is_empty() {
            let child_est = estimate_fields_min_tokens(&f.children);
            if f.nested_is_array {
                // Assume at least 4 steps/items for an array of structured objects
                child_est.saturating_mul(4) + 4
            } else {
                child_est
            }
        } else if f.type_expr.starts_with("list") {
            32
        } else if f.type_expr == "str" {
            12
        } else {
            3
        };
        tokens = tokens.saturating_add(key_tokens).saturating_add(val_tokens);
    }
    tokens
}

/// Suggest a token split. Enforcement depends on the endpoint.
pub fn compute_reserve_budget(
    max_tokens: u32,
    reserve_tokens: u32,
    target: BudgetTarget,
    schema: Option<&SchemaDocument>,
) -> Result<BudgetAdvice, BudgetError> {
    if max_tokens <= reserve_tokens || max_tokens == 0 {
        return Err(BudgetError::InvalidBudget {
            max_tokens,
            reserve_tokens,
        });
    }

    let reasoning_max_tokens = max_tokens - reserve_tokens;
    let estimated_schema_min_tokens = schema.map(|doc| estimate_fields_min_tokens(&doc.fields));

    let mut warnings = Vec::new();
    if reserve_tokens < 128 {
        warnings.push(format!(
            "reserve_tokens ({reserve_tokens}) is under 128; multi-field JSON objects risk finish_reason='length' truncation."
        ));
    }
    if let Some(est) = estimated_schema_min_tokens
        && reserve_tokens < est
    {
        warnings.push(format!(
            "Estimated minimum JSON payload for schema '{}' is ~{est} tokens, exceeding reserve_tokens ({reserve_tokens}). Increase --reserve to at least {}.",
            schema.map(|s| s.name.as_str()).unwrap_or("schema"),
            ((est / 64) + 1) * 64
        ));
    }
    if reasoning_max_tokens < 512 {
        warnings.push(format!(
            "reasoning_max_tokens ({reasoning_max_tokens}) is tight; consider raising --max-tokens to at least 2048 for reasoning models."
        ));
    }

    let config_snippet = match target {
        BudgetTarget::OpenRouter => format!(
            r#"{{
  "max_tokens": {max_tokens},
  "reasoning": {{
    "max_tokens": {reasoning_max_tokens}
  }}
}}"#
        ),
        BudgetTarget::Vllm => format!(
            r#"{{
  "max_tokens": {max_tokens},
  "thinking_token_budget": {reasoning_max_tokens}
}}"#
        ),
        BudgetTarget::LiteLLM => format!(
            r#"litellm.completion(
    model=model,
    messages=messages,
    max_tokens={max_tokens},
    extra_body={{"reasoning": {{"max_tokens": {reasoning_max_tokens}}}}},
    response_format=response_format,
)"#
        ),
        BudgetTarget::Dspy => format!(
            r#"lm = dspy.LM(
    model,
    max_tokens={max_tokens},
    extra_body={{"reasoning": {{"max_tokens": {reasoning_max_tokens}}}}},
)"#
        ),
        BudgetTarget::Ax => format!(
            r#"const llm = ai({{
  name: "openai",
  config: {{
    model,
    maxTokens: {max_tokens},
  }},
  options: {{
    thinkingTokenBudget: {reasoning_max_tokens},
  }},
}});"#
        ),
    };

    let upstream_note = "Check whether vLLM or your provider honors the requested split with `tapelint probe --mode starvation`.".to_string();

    Ok(BudgetAdvice {
        target,
        max_tokens,
        reserve_tokens,
        reasoning_max_tokens,
        estimated_schema_min_tokens,
        warnings,
        upstream_note,
        config_snippet,
    })
}
