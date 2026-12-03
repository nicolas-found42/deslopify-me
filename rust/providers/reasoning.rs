//! Reasoning controls exposed by the writer model catalogs and APIs.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{Member, OPENROUTER, ReasoningEffort};

use ReasoningEffort::{High, Low, Max, Medium, Minimal, Off, On, XHigh};

const ORDER: &[ReasoningEffort] = &[Off, On, Minimal, Low, Medium, High, XHigh, Max];

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ReasoningCapabilities {
    pub(super) efforts: Vec<ReasoningEffort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) temperature: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) response_format: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) max_output: Option<u64>,
}

impl ReasoningEffort {
    fn api_name(self) -> &'static str {
        match self {
            Off => "none",
            On => "on",
            Minimal => "minimal",
            Low => "low",
            Medium => "medium",
            High => "high",
            XHigh => "xhigh",
            Self::Ultra => "ultra",
            Max => "max",
        }
    }
}

impl ReasoningCapabilities {
    fn listed(values: &[Value], mandatory: bool) -> Vec<ReasoningEffort> {
        ORDER
            .iter()
            .copied()
            .filter(|&level| {
                !(mandatory && level == Off)
                    && values
                        .iter()
                        .any(|value| value.as_str() == Some(level.api_name()))
            })
            .collect()
    }

    pub(super) fn from_catalog(provider: &str, model: &Value) -> Option<Self> {
        match provider {
            OPENROUTER => {
                let parameters = model["supported_parameters"].as_array();
                let supports = |name: &str| parameters.map(|items| items.iter().any(|v| v == name));
                let capability = model.get("reasoning");
                if capability.is_none() && parameters.is_none() {
                    return None;
                }
                let efforts = match capability.filter(|info| {
                    info.is_object()
                        && (supports("reasoning") != Some(false)
                            || supports("reasoning_effort") == Some(true))
                }) {
                    Some(info) => {
                        let mandatory = info["mandatory"] == true;
                        match info.get("supported_efforts") {
                            Some(Value::Array(values)) => Self::listed(values, mandatory),
                            Some(Value::Null) => ORDER
                                .iter()
                                .copied()
                                .filter(|level| *level != On && (!mandatory || *level != Off))
                                .collect(),
                            None if !mandatory
                                && (info["default_enabled"].is_boolean()
                                    || info["supports_max_tokens"] == true
                                    || supports("reasoning") == Some(true)) =>
                            {
                                vec![Off, On]
                            }
                            _ => Vec::new(),
                        }
                    }
                    None => Vec::new(),
                };
                Some(Self {
                    efforts,
                    temperature: supports("temperature"),
                    response_format: supports("response_format"),
                    max_output: output_limit(&model["top_provider"]["max_completion_tokens"]),
                })
            }
            "opencode-go" => {
                let capabilities = model.get("capabilities")?.as_object()?;
                let reasoning = capabilities.get("reasoning").unwrap_or(&Value::Null);
                // This app uses Go's Chat Completions endpoint.
                let efforts = reasoning["effort"]
                    .as_array()
                    .filter(|_| {
                        reasoning["supported"] == true
                            && model["api"]["chat-completions"].is_object()
                    })
                    .map_or_else(Vec::new, |values| Self::listed(values, false));
                Some(Self {
                    efforts,
                    temperature: model["capabilities"]["temperature"].as_bool(),
                    response_format: model["capabilities"]["structured_output"].as_bool(),
                    max_output: output_limit(&model["limit"]["output"]),
                })
            }
            _ => None,
        }
    }
}

fn output_limit(value: &Value) -> Option<u64> {
    value.as_u64().filter(|limit| *limit > 0)
}

// Existing saved writers have no catalog metadata. Use only specific,
// documented model IDs until the catalog supplies current information.
fn known_efforts(provider: &str, model: &str) -> &'static [ReasoningEffort] {
    match (provider, model) {
        (OPENROUTER, "qwen/qwen3.7-flash" | "nvidia/nemotron-3-nano-30b-a3b") => &[Off, On],
        (OPENROUTER, "deepseek/deepseek-v4-flash") => &[Off, High, XHigh],
        (OPENROUTER, "openai/gpt-oss-20b" | "openai/gpt-oss-120b") => &[Low, Medium, High],
        (OPENROUTER, "openai/gpt-5.5" | "openai/gpt-5.4") => &[Off, Low, Medium, High, XHigh],
        (OPENROUTER, "openai/gpt-5.5-pro") => &[Medium, High, XHigh],
        (OPENROUTER, "google/gemini-3.1-pro-preview") => &[Low, Medium, High],
        (OPENROUTER, "z-ai/glm-5.4") => &[Low, High, Max],
        ("groq", "openai/gpt-oss-20b" | "openai/gpt-oss-120b") => &[Low, Medium, High],
        ("groq", "qwen/qwen3.8-27b") => &[Off, Low, Medium, High],
        ("groq", "meta-models/muse-spark-open") => &[Low, Medium, High, XHigh],
        ("zai" | "zai-coding", "glm-4.6" | "glm-4.7" | "glm-5" | "glm-5.1") => &[Off, On],
        ("zai" | "zai-coding", "glm-5.2") => &[Off, High, Max],
        ("zai" | "zai-coding", "glm-5.3" | "glm-5.3-flash" | "glm-5.4") => &[Low, High, Max],
        ("ollama", "gpt-oss:20b" | "gpt-oss:120b" | "gpt-oss:20b-cloud" | "gpt-oss:120b-cloud") => {
            &[Low, Medium, High]
        }
        ("meta", "muse-wonder-1.0" | "muse-spark-1.3" | "muse-ember-1.0") => {
            &[Minimal, Low, Medium, High, XHigh, Max]
        }
        (
            "meta",
            "muse-spark-1.3-contributor"
            | "muse-spark-1.2-contributor"
            | "muse-spark-1.2"
            | "muse-spark-1.1",
        ) => &[Minimal, Low, Medium, High, XHigh],
        _ => &[],
    }
}

fn efforts<'a>(
    provider: &str,
    model: &str,
    capability: Option<&'a ReasoningCapabilities>,
) -> &'a [ReasoningEffort] {
    capability.map_or_else(|| known_efforts(provider, model), |info| &info.efforts)
}

impl Member {
    pub fn reasoning_capabilities_known(&self) -> bool {
        self.reasoning_capabilities.is_some()
            || !known_efforts(&self.provider, &self.model).is_empty()
    }

    pub fn reasoning_effort_options(&self) -> Vec<ReasoningEffort> {
        self.supported_reasoning_efforts().to_vec()
    }

    pub fn reasoning_effort_problem(&self) -> Option<String> {
        let effort = self.reasoning_effort?;
        (!self.supported_reasoning_efforts().contains(&effort))
            .then(|| format!("{} does not support the saved {} reasoning choice; choose a supported level or Default", self.spec(), effort.label()))
    }

    fn supported_reasoning_efforts(&self) -> &[ReasoningEffort] {
        efforts(
            &self.provider,
            &self.model,
            self.reasoning_capabilities.as_ref(),
        )
    }

    pub(super) fn explicit_reasoning_capability(&self) -> Option<&ReasoningCapabilities> {
        self.reasoning_effort?;
        self.reasoning_capabilities.as_ref()
    }
}

pub(super) fn output_budget(member: &Member, default: u64) -> u64 {
    let Some(effort) = member.reasoning_effort else {
        return default;
    };
    let minimum = match effort {
        Off => default,
        High | XHigh | ReasoningEffort::Ultra | Max => 16384,
        _ => 8192,
    };
    let limit = member
        .explicit_reasoning_capability()
        .and_then(|info| info.max_output);
    limit.map_or(default.max(minimum), |limit| {
        default.max(minimum).min(limit)
    })
}

pub(super) fn allows_temperature(member: &Member) -> bool {
    if member.reasoning_effort.is_none() {
        return true;
    }
    member
        .explicit_reasoning_capability()
        .and_then(|info| info.temperature)
        .unwrap_or_else(|| {
            !matches!(
                (member.provider.as_str(), member.model.as_str()),
                (
                    OPENROUTER,
                    "openai/gpt-5.5" | "openai/gpt-5.4" | "openai/gpt-5.5-pro"
                )
            )
        })
}

pub(super) fn allows_json_mode(member: &Member) -> bool {
    member
        .explicit_reasoning_capability()
        .and_then(|info| info.response_format)
        != Some(false)
}

pub(super) fn apply_reasoning(member: &Member, fields: &mut Map<String, Value>) {
    let Some(effort) = member.reasoning_effort else {
        return;
    };
    match member.provider.as_str() {
        OPENROUTER => {
            let reasoning = match effort {
                On => json!({"enabled": true}),
                Off if member.supported_reasoning_efforts().contains(&On) => {
                    json!({"enabled": false})
                }
                _ => json!({"effort": effort.api_name()}),
            };
            fields.insert("reasoning".into(), reasoning);
            fields.entry("provider").or_insert_with(|| json!({}))["require_parameters"] =
                json!(true);
        }
        "zai" | "zai-coding" => {
            let thinking = if effort == Off { "disabled" } else { "enabled" };
            fields.insert("thinking".into(), json!({"type": thinking}));
            if !matches!(effort, Off | On) {
                fields.insert("reasoning_effort".into(), json!(effort.api_name()));
            }
        }
        "ollama" if effort == On => {
            // On appears only for boolean thinking. Ollama's compatibility API
            // converts documented string efforts to true for those models.
            fields.insert("reasoning_effort".into(), json!("high"));
        }
        "groq" if member.model == "qwen/qwen3.8-27b" && effort != Off => {
            fields.insert("reasoning_effort".into(), json!(effort.api_name()));
            // Groq's raw reasoning format puts the trace in the document text.
            fields.insert("reasoning_format".into(), json!("parsed"));
        }
        _ => {
            fields.insert("reasoning_effort".into(), json!(effort.api_name()));
        }
    }
}
