use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::LintSeverity;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config file {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse TOML config {path}: {source}")]
    Toml {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleOverride {
    Error,
    Warning,
    Info,
    Off,
}

impl RuleOverride {
    pub fn to_severity(self) -> Option<LintSeverity> {
        match self {
            Self::Error => Some(LintSeverity::Error),
            Self::Warning => Some(LintSeverity::Warning),
            Self::Info => Some(LintSeverity::Info),
            Self::Off => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CausalPairConfig {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetConfig {
    #[serde(default = "default_max_tokens")]
    pub default_max_tokens: u32,
    #[serde(default = "default_reserve_tokens")]
    pub default_reserve_tokens: u32,
    #[serde(default = "default_target")]
    pub default_target: String,
}

fn default_max_tokens() -> u32 {
    8192
}

fn default_reserve_tokens() -> u32 {
    256
}

fn default_target() -> String {
    "openrouter".to_string()
}

impl Default for BudgetConfig {
    fn default() -> Self {
        Self {
            default_max_tokens: default_max_tokens(),
            default_reserve_tokens: default_reserve_tokens(),
            default_target: default_target(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TapelintConfig {
    #[serde(default)]
    pub rules: HashMap<String, RuleOverride>,
    #[serde(default)]
    pub causal_pairs: Vec<CausalPairConfig>,
    #[serde(default)]
    pub budget: BudgetConfig,
}

impl TapelintConfig {
    pub fn from_toml_str(content: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(content)
    }

    pub fn from_file(path: &Path) -> Result<Self, ConfigError> {
        let raw = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        toml::from_str(&raw).map_err(|source| ConfigError::Toml {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Walk upward from `start_dir` looking for `tapelint.toml`.
    pub fn discover(start_dir: &Path) -> Result<Option<(PathBuf, Self)>, ConfigError> {
        let start_dir = std::path::absolute(start_dir).map_err(|source| ConfigError::Io {
            path: start_dir.into(),
            source,
        })?;
        let mut current = if start_dir.is_file() {
            start_dir.parent().map(Path::to_path_buf)
        } else {
            Some(start_dir.to_path_buf())
        };
        while let Some(dir) = current {
            let candidate = dir.join("tapelint.toml");
            if candidate.is_file() {
                let cfg = Self::from_file(&candidate)?;
                return Ok(Some((candidate, cfg)));
            }
            current = dir.parent().map(Path::to_path_buf);
        }
        Ok(None)
    }

    /// Resolve severity override by either rule code (`TL001`) or legacy name (`L1_ALPHABETICAL_ORDER`).
    pub fn resolve_rule_severity(
        &self,
        rule_id: &str,
        rule_name: &str,
        default: LintSeverity,
    ) -> Option<LintSeverity> {
        if let Some(ov) = self
            .rules
            .get(rule_id)
            .or_else(|| self.rules.get(rule_name))
        {
            return ov.to_severity();
        }
        Some(default)
    }

    pub fn example_toml() -> &'static str {
        r#"# tapelint configuration

[rules]
# Override severity per rule code (`error`, `warning`, `info`, or `off`)
# TL001 = "error"   # L1_ALPHABETICAL_ORDER
# TL002 = "error"   # L1_NESTED_CAUSAL_ORDER
# TL003 = "info"    # L1_NESTED_POSTHOC_JUSTIFICATION
# TL004 = "warning" # L1_ORDER_HAZARD
# TL005 = "error"   # L2_CONCLUSION_COLLAPSE
# TL006 = "warning" # L3_OPERAND_OMISSION
# TL007 = "error"   # L5_UNBOUNDED_LOOP
# TL008 = "error"   # C1_PROMPT_SCHEMA_CONFLICT
# TL009 = "error"   # C2_HARD_CONSTRAINT_ON_REASONING
# TL010 = "warning" # D1_DECODER_HAZARD

# Optional custom domain causal pairs:
# [[causal_pairs]]
# inputs = ["dose", "patient_weight_kg"]
# outputs = ["safe_to_administer", "adjusted_dose_mg"]

[budget]
default_max_tokens = 8192
default_reserve_tokens = 256
default_target = "openrouter"
"#
    }
}
