//! Model catalogs exposed by installed writer CLIs.

use super::{Cli, Listing, Served, config_dir, home};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

impl Cli {
    /// The models this CLI reports, or `None` when the listing fails, times out,
    /// or has no models.
    pub(in crate::providers) fn served_models(self) -> Option<Vec<Served>> {
        let args = match self.list_models {
            Listing::Read(read) => {
                let models = read();
                return (!models.is_empty()).then_some(models);
            }
            Listing::Command(args) => args,
        };
        let exe = self.executable()?;
        let mut models = parse_listing(&command_output(&exe, args)?);
        if models.is_empty() {
            return None;
        }
        if self.commands[0] == "opencode" {
            add_opencode_details(&exe, &mut models);
        }
        Some(models)
    }
}

fn read_json(path: &Path) -> Value {
    std::fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default()
}

/// Reads `[id, name, context]` fields from each JSON model entry; `context` may be absent.
fn served<'a>(
    items: impl IntoIterator<Item = &'a Value>,
    id: &str,
    name: &str,
    context: Option<&str>,
) -> Vec<Served> {
    items
        .into_iter()
        .filter_map(|item| {
            let id = item[id].as_str().filter(|id| !id.is_empty())?;
            Some(Served {
                context: context.and_then(|key| positive(&item[key])),
                ..Served::new(id, item[name].as_str().unwrap_or_default())
            })
        })
        .collect()
}

fn positive(value: &Value) -> Option<i64> {
    value.as_i64().filter(|n| *n > 0)
}

/// A list price in USD per million tokens.
fn rate(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite() && *n >= 0.0)
}

/// Claude Code has no listing command. Its aliases always resolve to the latest
/// model in each family; the account's extra options are cached in `.claude.json`,
/// next to the API list prices Claude Code uses for its cost estimates.
pub(super) fn claude_models() -> Vec<Served> {
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").map_or_else(
        || home().join(".claude.json"),
        |dir| PathBuf::from(dir).join(".claude.json"),
    );
    claude_listing(&read_json(&config))
}

fn claude_listing(cached: &Value) -> Vec<Served> {
    let mut models: Vec<_> = [
        ("fable", "Latest Fable"),
        ("opus", "Latest Opus"),
        ("sonnet", "Latest Sonnet"),
        ("haiku", "Latest Haiku"),
    ]
    .map(|(id, name)| Served::new(id, name))
    .into();
    models.extend(served(
        cached["additionalModelOptionsCache"]
            .as_array()
            .into_iter()
            .flatten(),
        "value",
        "label",
        None,
    ));
    for model in &mut models {
        // A `[1m]` suffix selects the model's 1M-token context window.
        let base = model.id.strip_suffix("[1m]");
        if base.is_some() {
            model.context = Some(1_000_000);
        }
        let costs = &cached["additionalModelCostsCache"][base.unwrap_or(&model.id)];
        model.price = rate(&costs["inputTokens"]).zip(rate(&costs["outputTokens"]));
    }
    models
}

/// Codex caches the models its account can use in `models_cache.json`.
pub(super) fn codex_models() -> Vec<Served> {
    codex_listing(&read_json(
        &config_dir("CODEX_HOME", ".codex").join("models_cache.json"),
    ))
}

fn codex_listing(cache: &Value) -> Vec<Served> {
    served(
        cache["models"].as_array().into_iter().flatten(),
        "slug",
        "display_name",
        Some("context_window"),
    )
}

/// Kimi Code defines its models in `config.toml`; `-m` takes the table key.
pub(super) fn kimi_models() -> Vec<Served> {
    let path = config_dir("KIMI_CODE_HOME", ".kimi-code").join("config.toml");
    std::fs::read_to_string(path)
        .map(|text| kimi_listing(&text))
        .unwrap_or_default()
}

fn kimi_listing(config: &str) -> Vec<Served> {
    let Ok(config) = toml::from_str::<toml::Table>(config) else {
        return vec![];
    };
    config
        .get("models")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .map(|(id, model)| {
            let name = model.get("display_name").and_then(toml::Value::as_str);
            Served {
                context: model
                    .get("max_context_size")
                    .and_then(toml::Value::as_integer)
                    .filter(|n| *n > 0),
                ..Served::new(id, name.unwrap_or_default())
            }
        })
        .collect()
}

/// Vibe caches the catalog it fetched from Mistral in `model_catalog_cache.json`.
pub(super) fn vibe_models() -> Vec<Served> {
    vibe_listing(&read_json(
        &config_dir("VIBE_HOME", ".vibe").join("model_catalog_cache.json"),
    ))
}

fn vibe_listing(cache: &Value) -> Vec<Served> {
    served(
        cache
            .as_object()
            .into_iter()
            .flat_map(|entries| entries.values())
            .flat_map(|entry| entry["payload"]["models"].as_array().into_iter().flatten()),
        "id",
        "label",
        Some("max_context_length"),
    )
}

/// Runs a listing command for at most 30 seconds and returns what it printed if it succeeded.
/// Output goes to a private temporary file, not a pipe: some CLIs exit before a pipe
/// drains, which cuts a long listing short.
fn command_output(exe: &Path, args: &[&str]) -> Option<String> {
    let file = tempfile::NamedTempFile::new().ok()?;
    let mut child = std::process::Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(file.reopen().ok()?)
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    status
        .success()
        .then(|| std::fs::read_to_string(file.path()).ok())
        .flatten()
}

/// Adds the context window and list price OpenCode records for each listed model.
fn add_opencode_details(exe: &Path, models: &mut [Served]) {
    let Some(text) = command_output(exe, &["api", "GET", "/api/model"]) else {
        return;
    };
    let details = opencode_details(&text);
    for model in models {
        if let Some((context, price)) = details.get(&model.id) {
            model.context = *context;
            model.price = *price;
        }
    }
}

/// Maps `provider/model` to its context window and list price. The response also holds
/// each provider's settings, API keys included; only the fields read here are kept.
fn opencode_details(
    text: &str,
) -> std::collections::HashMap<String, (Option<i64>, Option<(f64, f64)>)> {
    let Ok(payload) = serde_json::from_str::<Value>(text) else {
        return Default::default();
    };
    payload["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| {
            let id = format!(
                "{}/{}",
                model["providerID"].as_str()?,
                model["id"].as_str()?
            );
            // The first entry is the base rate; later ones are long-context tiers.
            let cost = if model["cost"].is_array() {
                &model["cost"][0]
            } else {
                &model["cost"]
            };
            let price = rate(&cost["input"]).zip(rate(&cost["output"]));
            Some((id, (positive(&model["limit"]["context"]), price)))
        })
        .collect()
}

/// Reads one model per line: a bare ID, `ID<TAB>Name`, or `ID - Name`.
/// Headers, tips, and progress lines have a space before any separator and are skipped.
fn parse_listing(text: &str) -> Vec<Served> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (id, name) = line
                .split_once('\t')
                .or_else(|| line.split_once(" - "))
                .unwrap_or((line, ""));
            let id = id.trim();
            if id.is_empty() || id.contains(char::is_whitespace) {
                return None;
            }
            let name = name.trim();
            let name = ["(current, default)", "(default)", "(current)"]
                .iter()
                .find_map(|mark| name.strip_suffix(mark))
                .unwrap_or(name)
                .trim_end();
            Some(Served::new(id, name))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn listings_keep_every_model_line_and_skip_headers_and_tips() {
        let pairs = |text| {
            parse_listing(text)
                .into_iter()
                .map(|model| format!("{}|{}", model.id, model.name))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            pairs("openrouter/z-ai/glm-5.4\ngoogle-vertex/claude-opus-5-5@default\n"),
            [
                "openrouter/z-ai/glm-5.4|",
                "google-vertex/claude-opus-5-5@default|"
            ]
        );
        assert_eq!(
            pairs(
                "Available models\n\nauto - Auto (current, default)\ngpt-5.3-codex - Codex 5.3\n\nTip: use --model <id> (or /model <id> in interactive mode) to switch.\n"
            ),
            ["auto|Auto", "gpt-5.3-codex|Codex 5.3"]
        );
        assert_eq!(
            pairs("Fetching available models...\ngemini-4-neon-high\tGemini 4 Neon (High)\n"),
            ["gemini-4-neon-high|Gemini 4 Neon (High)"]
        );
    }

    #[test]
    fn kimi_and_vibe_listings_read_every_model_their_cli_saved() {
        let kimi = kimi_listing(
            r#"
default_model = "kimi-code/k3"
[models."kimi-code/k3"]
model = "k3"
display_name = "K3"
max_context_size = 1048576
[models."kimi-code/k3.1-pro"]
model = "k3.1-pro"
"#,
        );
        assert_eq!(
            kimi,
            [
                Served {
                    context: Some(1_048_576),
                    ..Served::new("kimi-code/k3", "K3")
                },
                Served::new("kimi-code/k3.1-pro", "")
            ]
        );
        let vibe = vibe_listing(&json!({
            "cache-key": {"payload": {"models": [
                {"id": "mistral-large-4-0", "label": "Mistral Large 4", "max_context_length": 1048576},
                {"id": "zai-glm-5-3", "label": "GLM 5.3 (Mistral Hosted)"}
            ]}}
        }));
        assert_eq!(
            vibe,
            [
                Served {
                    context: Some(1_048_576),
                    ..Served::new("mistral-large-4-0", "Mistral Large 4")
                },
                Served::new("zai-glm-5-3", "GLM 5.3 (Mistral Hosted)")
            ]
        );
        assert!(kimi_listing("not toml [").is_empty());
        assert!(vibe_listing(&Value::Null).is_empty());
    }

    #[test]
    fn claude_and_codex_listings_carry_the_context_and_prices_their_cli_saved() {
        let claude = claude_listing(&json!({
            "additionalModelOptionsCache": [{"value": "claude-fable-5-1[1m]", "label": "Fable 5.1 (1M)"}],
            "additionalModelCostsCache": {
                "claude-fable-5-1": {"inputTokens": 10, "outputTokens": 50},
                "opus": {"inputTokens": "free"}
            }
        }));
        assert_eq!(claude[0], Served::new("fable", "Latest Fable"));
        assert_eq!(claude[1].price, None, "an unreadable price is left out");
        assert_eq!(
            claude[4],
            Served {
                context: Some(1_000_000),
                price: Some((10.0, 50.0)),
                ..Served::new("claude-fable-5-1[1m]", "Fable 5.1 (1M)")
            }
        );
        let codex = codex_listing(&json!({"models": [
            {"slug": "gpt-6.2-sol", "display_name": "GPT-6.2 Sol", "context_window": 500000, "max_context_window": 872000},
            {"slug": "gpt-6-luna", "context_window": 0}
        ]}));
        assert_eq!(
            codex,
            [
                Served {
                    context: Some(500_000),
                    ..Served::new("gpt-6.2-sol", "GPT-6.2 Sol")
                },
                Served::new("gpt-6-luna", "")
            ]
        );
    }

    #[test]
    fn opencode_details_keep_only_context_and_base_price_by_listing_id() {
        let details = opencode_details(
            &json!({"location": "/", "data": [
                {"id": "glm-5.4", "providerID": "opencode-go", "settings": {"apiKey": "synthetic"},
                 "limit": {"context": 1000000}, "cost": [
                    {"input": 1.4, "output": 4.4},
                    {"input": 2.8, "output": 8.8, "tier": {"type": "context", "size": 200000}}
                 ]},
                {"id": "old", "providerID": "legacy", "cost": {"input": 0, "output": 0}},
                {"id": "no-provider"}
            ]})
            .to_string(),
        );
        assert_eq!(details.len(), 2);
        assert_eq!(
            details["opencode-go/glm-5.4"],
            (Some(1_000_000), Some((1.4, 4.4)))
        );
        assert_eq!(details["legacy/old"], (None, Some((0.0, 0.0))));
        assert!(
            opencode_details("{\"data\": [").is_empty(),
            "cut-off output is ignored"
        );
    }
}
