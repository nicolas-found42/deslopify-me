use super::{ProviderError, chat::StreamResult};
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::{io::AsyncWriteExt, process::Command};

#[derive(Clone, Copy, Debug)]
pub(super) struct Cli {
    commands: &'static [&'static str],
    docs: &'static str,
    pub signin: &'static str,
    list_models: Listing,
}

/// Where a CLI reports the models it serves.
#[derive(Clone, Copy, Debug)]
enum Listing {
    /// Arguments that print one model per line.
    Command(&'static [&'static str]),
    /// A reader for the model list the CLI keeps on disk.
    Read(fn() -> Vec<Served>),
}

/// One model a CLI serves, with the context window and list price the CLI records, if any.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Served {
    pub id: String,
    pub name: String,
    pub context: Option<i64>,
    /// USD per million input and output tokens.
    pub price: Option<(f64, f64)>,
}

impl Served {
    fn new(id: &str, name: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            ..Self::default()
        }
    }
}

const fn cli(
    commands: &'static [&'static str],
    docs: &'static str,
    signin: &'static str,
    list_models: Listing,
) -> Cli {
    Cli {
        commands,
        docs,
        signin,
        list_models,
    }
}

pub(super) const CLAUDE: Cli = cli(
    &["claude"],
    "https://code.claude.com/docs",
    "run `claude auth login --claudeai`.",
    Listing::Read(claude_models),
);
pub(super) const CODEX: Cli = cli(
    &["codex"],
    "https://github.com/openai/codex",
    "run `codex login` and choose Sign in with ChatGPT.",
    Listing::Read(codex_models),
);
pub(super) const KIMI: Cli = cli(
    &["kimi"],
    "https://moonshotai.github.io/kimi-code/",
    "run `kimi login`.",
    Listing::Read(kimi_models),
);
pub(super) const ANTIGRAVITY: Cli = cli(
    &["agy"],
    "https://antigravity.google/docs/cli",
    "start `agy` and sign in.",
    Listing::Command(&["models"]),
);
pub(super) const OPENCODE: Cli = cli(
    &["opencode"],
    "https://opencode.ai/docs/",
    "run `opencode auth login` and connect the selected model's provider.",
    Listing::Command(&["models"]),
);
pub(super) const MUSE: Cli = cli(
    &["muse"],
    "https://dev.meta.ai/docs/muse-code",
    "run `muse login`.",
    Listing::Command(&["exec", "--provider", "meta", "--list-models"]),
);
pub(super) const VIBE: Cli = cli(
    &["vibe"],
    "https://docs.mistral.ai/vibe/code/cli",
    "run `vibe --setup` and follow the sign-in instructions.",
    Listing::Read(vibe_models),
);

const OPENCODE_CONFIG: &str = r#"{"mcp":{"servers":{}},"permissions":[{"action":"*","resource":"*","effect":"deny"}],"plugins":[],"instructions":[]}"#;
const OPENCODE_V1_CONFIG: &str =
    r#"{"mcp":{},"permission":{"*":"deny"},"plugin":[],"instructions":[]}"#;
const FILE_REQUEST: &str =
    "Follow the editing instructions in the attached file. Return only the requested JSON.";
// Kimi accepts the prompt via argv. Set it inside Node so the draft stays off the OS command line.
const KIMI_STDIN: &str = r#"
const fs = require('node:fs');
const {pathToFileURL} = require('node:url');
const [entry, ...args] = process.argv.slice(1);
const prompt = fs.readFileSync(0, 'utf8');
process.argv = [process.execPath, entry, ...args, '-p', prompt];
import(pathToFileURL(entry).href).catch(error => { console.error(error.message); process.exitCode = 1; });
"#;

fn find_command(commands: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    commands.iter().find_map(|name| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|path| {
                use std::os::unix::fs::PermissionsExt;
                path.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
            .and_then(|path| std::path::absolute(path).ok())
    })
}

impl Cli {
    pub(super) fn executable(self) -> Option<PathBuf> {
        find_command(self.commands)
    }

    pub(super) fn install_hint(self) -> String {
        format!(
            "Install `{}` and make it available on PATH. {}",
            self.commands[0], self.docs
        )
    }

    /// The models this CLI reports, or `None` when the listing fails, times out,
    /// or has no models.
    pub(super) fn served_models(self) -> Option<Vec<Served>> {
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

    fn failed(self, label: &str, output: &str) -> ProviderError {
        let output = output.to_ascii_lowercase();
        let (name, message) = if [
            "not logged in",
            "not signed in",
            "sign in",
            "please log in",
            "please login",
            "authentication",
            "unauthorized",
            "credentials not found",
            "no credentials",
            "no credential configured",
            "api key",
            "api_key",
            "auth required",
            "provider no auth",
            "providerautherror",
            "no provider configured",
            "no default model",
        ]
        .iter()
        .any(|word| output.contains(word))
        {
            (
                "AuthenticationError",
                format!(
                    "Authentication required for {label}. To continue, {}",
                    self.signin
                ),
            )
        } else if [
            "rate limit",
            "usage limit",
            "too many requests",
            "status 429",
        ]
        .iter()
        .any(|word| output.contains(word))
        {
            ("RateLimitError", format!("{label} reached a rate limit."))
        } else if output.contains("unknown model")
            || output.contains("model not found")
            || (output.contains("model")
                && ["does not exist", "lack access", "not available"]
                    .iter()
                    .any(|words| output.contains(words)))
        {
            (
                "InvalidModel",
                format!(
                    "{label}: this model does not exist or your account cannot use it. Choose another model ID."
                ),
            )
        } else {
            (
                "CliError",
                format!(
                    "{label} could not complete the rewrite. Check the CLI's model and account configuration."
                ),
            )
        };
        ProviderError::new(name, message)
    }
}

fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

fn private_file(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?
        .write_all(data.as_ref())
}

fn file_if_present(source: &Path, target: &Path) -> io::Result<()> {
    match std::fs::read(source) {
        Ok(data) => {
            std::fs::create_dir_all(target.parent().unwrap())?;
            private_file(target, data)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn configure_kimi(command: &mut Command, work: &Path) -> io::Result<()> {
    let source = config_dir("KIMI_CODE_HOME", ".kimi-code");
    let profile = work.join("kimi");
    std::fs::create_dir(&profile)?;
    file_if_present(&source.join("device_id"), &profile.join("device_id"))?;
    let config = match std::fs::read_to_string(source.join("config.toml")) {
        Ok(config) => config,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let mut config: toml::Table = toml::from_str(&config).map_err(io::Error::other)?;
    config.retain(|key, _| ["providers", "models", "thinking", "default_model"].contains(&key));
    if let Some(providers) = config.get("providers").and_then(toml::Value::as_table) {
        for provider in providers.values() {
            let Some(key) = provider
                .get("oauth")
                .and_then(|value| value.get("key"))
                .and_then(toml::Value::as_str)
            else {
                continue;
            };
            let path = Path::new(key);
            if !path
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
            {
                return Err(io::Error::other("Invalid Kimi OAuth path"));
            }
            let Some(name) = path.file_name() else {
                continue;
            };
            let credential =
                PathBuf::from("credentials").join(format!("{}.json", name.to_string_lossy()));
            for entry in [path, credential.as_path()] {
                if !profile.join(entry).exists() {
                    file_if_present(&source.join(entry), &profile.join(entry))?;
                }
            }
        }
    }
    config.extend(toml::from_str::<toml::Table>(
        "telemetry = false\nbuiltin_product_skills = false\nmerge_all_available_skills = false\n[tools]\nenabled = []\n",
    ).map_err(io::Error::other)?);
    private_file(
        &profile.join("config.toml"),
        toml::to_string(&config).map_err(io::Error::other)?,
    )?;
    private_file(
        &work.join("writer.md"),
        "---\nname: prose-writer\ndescription: Edit prose\ntools: []\nsubagents: []\n---\nEdit the supplied prose and return the requested JSON.\n",
    )?;
    command
        .env("KIMI_CODE_HOME", profile)
        .env("KIMI_CODE_TRUST_WORKSPACE", "1")
        .env("KIMI_DISABLE_TELEMETRY", "1")
        .env("KIMI_LOOP_MAX_STEPS_PER_TURN", "1")
        .env("KIMI_LOOP_MAX_ATTEMPTS_PER_STEP", "2")
        .env("KIMI_CODE_INFINITE_RETRY", "0");
    Ok(())
}

fn configure_vibe(command: &mut Command, work: &Path) -> io::Result<()> {
    let source = config_dir("VIBE_HOME", ".vibe");
    private_file(
        &work.join("config.toml"),
        concat!(
            "enable_connectors = false\nenable_auto_update = false\ndisabled_skills = [\"*\"]\n",
            "experimental_enable_remote_plugins = false\nexperimental_enable_registry_skills = false\n",
        ),
    )?;
    if let Ok(data) = std::fs::read_to_string(source.join(".env")) {
        if let Some(line) = data
            .lines()
            .find(|line| line.trim_start().starts_with("MISTRAL_API_KEY="))
        {
            private_file(&work.join(".env"), format!("{line}\n"))?;
        }
    }
    // Vibe can use the system keyring or an API key.
    command.env("VIBE_HOME", work);
    Ok(())
}

const CODEX_SUBSCRIPTION: &str = r#"forced_login_method="chatgpt""#;

fn subscription_environment(command: &mut Command, id: &str) {
    let overrides: &[&str] = match id {
        "claude" => &[
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_CUSTOM_HEADERS",
            "ANTHROPIC_PROFILE",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_SIMPLE",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_FOUNDRY",
            "CLAUDE_CODE_USE_VERTEX",
        ],
        "codex" => &[
            "CODEX_API_KEY",
            "CODEX_ACCESS_TOKEN",
            "OPENAI_API_KEY",
            "OPENAI_BASE_URL",
        ],
        _ => return,
    };
    for key in overrides {
        command.env_remove(key);
    }
}

fn subscription_active(id: &str, status: &[u8]) -> bool {
    match id {
        "claude" => serde_json::from_slice::<Value>(status).is_ok_and(|auth| {
            auth["loggedIn"] == true
                && auth["authMethod"] == "claude.ai"
                && auth["apiProvider"] == "firstParty"
        }),
        "codex" => String::from_utf8_lossy(status)
            .lines()
            .any(|line| line.trim().eq_ignore_ascii_case("Logged in using ChatGPT")),
        _ => false,
    }
}

async fn require_subscription(
    provider: &super::Provider,
    exe: &Path,
    work: &Path,
) -> Result<(), ProviderError> {
    let args: &[&str] = match provider.id {
        "claude" => &["auth", "status", "--json"],
        "codex" => &["-c", CODEX_SUBSCRIPTION, "login", "status"],
        _ => return Ok(()),
    };
    let mut command = Command::new(exe);
    command
        .args(args)
        .current_dir(work)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    subscription_environment(&mut command, provider.id);
    let result = tokio::time::timeout(Duration::from_secs(8), command.output()).await;
    let active = matches!(&result, Ok(Ok(output)) if output.status.success()
        && (subscription_active(provider.id, &output.stdout)
            || subscription_active(provider.id, &output.stderr)));
    if active {
        return Ok(());
    }
    if !matches!(result, Ok(Ok(_))) {
        return Err(ProviderError::new(
            "CliError",
            format!("Could not check the {} sign-in.", provider.label),
        ));
    }
    let cli = provider.cli.unwrap();
    Err(ProviderError::new(
        "AuthenticationError",
        format!(
            "{} needs a subscription sign-in. To continue, {}",
            provider.label, cli.signin
        ),
    ))
}

fn command_for(
    id: &str,
    exe: &Path,
    work: &Path,
    model: &str,
    input: &str,
    opencode_v1: bool,
) -> io::Result<(Command, String)> {
    let mut command = Command::new(exe);
    subscription_environment(&mut command, id);
    let file = work.join("prompt.txt");
    let mut stdin = input.to_owned();
    match id {
        "claude" => {
            command.args([
                "-p",
                "--output-format",
                "json",
                "--no-session-persistence",
                "--strict-mcp-config",
                "--mcp-config",
                r#"{"mcpServers":{}}"#,
                "--settings",
                r#"{"disableAllHooks":true}"#,
                "--setting-sources",
                "",
                "--disable-slash-commands",
                "--tools",
                "",
                "--max-turns",
                "1",
            ]);
        }
        "codex" => {
            command.args([
                "exec",
                "--json",
                "--skip-git-repo-check",
                "--ephemeral",
                "--ignore-user-config",
                "--ignore-rules",
                "-s",
                "read-only",
                "-c",
                "approval_policy=\"never\"",
                "-c",
                CODEX_SUBSCRIPTION,
                "-c",
                "web_search=\"disabled\"",
                "-c",
                "mcp_servers={}",
                "--disable",
                "shell_tool",
            ]);
        }
        "kimi" => {
            let entry = exe.canonicalize()?;
            if !matches!(
                entry.extension().and_then(std::ffi::OsStr::to_str),
                Some("mjs" | "cjs" | "js")
            ) {
                return Err(io::Error::other("Kimi Code requires the npm distribution"));
            }
            let node = find_command(&["node"])
                .ok_or_else(|| io::Error::other("Node.js is needed for Kimi Code"))?;
            command = Command::new(node);
            configure_kimi(&mut command, work)?;
            command
                .args(["-e", KIMI_STDIN])
                .arg(entry)
                .args(["--output-format", "stream-json", "--skills-dir", "."])
                .arg("--agent-file")
                .arg(work.join("writer.md"));
        }
        "antigravity" => {
            command.args(["--input-format", "stream-json", "--output-format", "stream-json", "--print-timeout", "3m",
                "--disable-slash-commands", "--sandbox", "--settings",
                r#"{"toolPermission":"strict","allowNonWorkspaceAccess":false,"permissions":{"allow":[],"ask":[],"deny":["command(*)","read_file(*)","write_file(*)","read_url(*)","mcp(*)"]}}"#]);
            stdin = format!("{}\n", json!({"event":"user","message":{"content":input}}));
        }
        "opencode" => {
            private_file(&file, input)?;
            let config = work.join("opencode.json");
            private_file(
                &config,
                if opencode_v1 {
                    OPENCODE_V1_CONFIG
                } else {
                    OPENCODE_CONFIG
                },
            )?;
            command
                .env("OPENCODE_CONFIG", config)
                .env_remove("OPENCODE_CONFIG_CONTENT")
                .env("XDG_CONFIG_HOME", work)
                .env("OPENCODE_DISABLE_DEFAULT_PLUGINS", "1");
            command.arg("run");
            if !opencode_v1 {
                command.arg("--standalone");
            }
            command.args(["--format", "json", "--file"]).arg(&file);
            stdin.clear();
        }
        "muse" => {
            private_file(&file, input)?;
            command
                .args([
                    "exec",
                    "--json",
                    "--provider",
                    "meta",
                    "--preset",
                    "empty",
                    "--no-session-log",
                    "--no-foreign-personal-context",
                    "--disable-shell",
                    "--disable-write",
                    "--disable-web-tools",
                    "--disable-reminders",
                    "--disable-request-user-input",
                    "--max-model-steps",
                    "1",
                    "--prompt-file",
                ])
                .arg(&file);
            stdin.clear();
        }
        "vibe" => {
            configure_vibe(&mut command, work)?;
            command.args([
                "--output",
                "streaming",
                "--enabled-tools",
                "deslopify_no_tools",
                "--max-turns",
                "1",
                "--trust",
            ]);
        }
        _ => return Err(io::Error::other("Unknown writer CLI")),
    }
    if model != "default" {
        if id == "opencode"
            && opencode_v1
            && let Some((name, variant)) = model.split_once('#')
        {
            command.args(["--model", name, "--variant", variant]);
        } else {
            command.args([if id == "kimi" { "-m" } else { "--model" }, model]);
        }
    }
    match id {
        "codex" => {
            command.arg("-");
        }
        "opencode" => {
            command.args(["--", FILE_REQUEST]);
        }
        "vibe" => {
            command.arg("-p");
        }
        _ => {}
    }
    command
        .current_dir(work)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok((command, stdin))
}

pub(super) async fn rewrite(
    provider: &super::Provider,
    model: &str,
    system: &str,
    prompt: &str,
    sink: &mut impl FnMut(&str),
) -> Result<StreamResult, ProviderError> {
    let cli = provider.cli.unwrap();
    let exe = cli
        .executable()
        .ok_or_else(|| ProviderError::new("CliError", cli.install_hint()))?;
    let work = tempfile::Builder::new()
        .prefix("deslop-writer-")
        .tempdir()
        .map_err(|_| {
            ProviderError::new("CliError", "Cannot create a temporary writer workspace.")
        })?;
    require_subscription(provider, &exe, work.path()).await?;
    let input = format!("{system}\n\n{prompt}");
    let opencode_v1 = if provider.id == "opencode" {
        let version = tokio::time::timeout(
            Duration::from_secs(4),
            Command::new(&exe)
                .arg("--version")
                .current_dir(work.path())
                .kill_on_drop(true)
                .output(),
        )
        .await;
        matches!(version, Ok(Ok(output)) if String::from_utf8_lossy(&output.stdout)
            .split_whitespace().any(|part| part.trim_start_matches('v').starts_with("1.")))
    } else {
        false
    };
    let (mut command, input) =
        command_for(provider.id, &exe, work.path(), model, &input, opencode_v1).map_err(|_| {
            let guidance = if provider.id == "kimi" {
                " Check that the npm distribution of Kimi Code and Node.js are on PATH and that Kimi’s configuration is readable."
            } else {
                ""
            };
            ProviderError::new("CliError", format!("Cannot prepare {}.{guidance}", provider.label))
        })?;
    let mut child = command
        .spawn()
        .map_err(|_| ProviderError::new("CliError", cli.install_hint()))?;
    let mut stdin = child.stdin.take().unwrap();
    let send = async move {
        let _ = stdin.write_all(input.as_bytes()).await;
    };
    let output = tokio::time::timeout(Duration::from_secs(180), async {
        let ((), output) = tokio::join!(send, child.wait_with_output());
        output
    })
    .await
    .map_err(|_| ProviderError::new("APITimeoutError", format!("{} timed out.", provider.label)))?
    .map_err(|_| {
        ProviderError::new(
            "CliError",
            format!("Cannot read the reply from {}.", provider.label),
        )
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let (result, errors) = decode(provider.id, &stdout);
    if !output.status.success() || !errors.is_empty() || result.text.trim().is_empty() {
        let diagnostics = format!("{errors}\n{}", String::from_utf8_lossy(&output.stderr));
        return Err(cli.failed(provider.label, &diagnostics));
    }
    sink(&result.text);
    Ok(result)
}

fn decode(id: &str, output: &str) -> (StreamResult, String) {
    let mut result = StreamResult::default();
    let mut errors = String::new();
    for event in output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
    {
        let kind = event["type"].as_str().unwrap_or_default();
        if matches!(kind, "error" | "turn.failed")
            || event["event"] == "error"
            || event["is_error"] == true
            || !event["error"].is_null()
            || (kind == "message_end" && event["message"]["stopReason"] == "error")
            || (event["event"] == "result"
                && !event["result"]["status"].is_null()
                && event["result"]["status"] != "SUCCESS")
            || matches!(
                event["payload_type"].as_str(),
                Some("run.terminal.failed" | "run.terminal.cancelled")
            )
        {
            errors.push_str(&event.to_string());
            errors.push('\n');
            continue;
        }
        let text = match id {
            "claude" if kind == "result" && event["is_error"] != true => event["result"].as_str(),
            "codex" if kind == "item.completed" && event["item"]["type"] == "agent_message" => {
                event.pointer("/item/text").and_then(Value::as_str)
            }
            "antigravity"
                if event["event"] == "step_update"
                    && matches!(
                        event["step_update"]["step_type"].as_str(),
                        Some("agent_response" | "planner_response")
                    ) =>
            {
                event
                    .pointer("/step_update/text_delta")
                    .and_then(Value::as_str)
            }
            "opencode" if kind == "text" => event.pointer("/part/text").and_then(Value::as_str),
            "muse" if event["payload_type"] == "run.terminal.completed" => {
                event.pointer("/payload/text").and_then(Value::as_str)
            }
            "kimi" if event["role"] == "assistant" => {
                for part in event["content"].as_array().into_iter().flatten() {
                    if part["type"] == "text"
                        && let Some(text) = part["text"].as_str()
                    {
                        result.text.push_str(text);
                    }
                }
                event["content"].as_str()
            }
            "vibe" if kind == "message" && event["role"] == "assistant" => {
                for part in event["content"].as_array().into_iter().flatten() {
                    if part["type"] == "text"
                        && let Some(text) = part["text"].as_str()
                    {
                        result.text.push_str(text);
                    }
                }
                None
            }
            _ => None,
        };
        if let Some(text) = text {
            result.text.push_str(text);
        }
        let usage = match id {
            "claude" if kind == "result" => &event["usage"],
            "kimi" => &event["usage"],
            "codex" if kind == "turn.completed" => &event["usage"],
            "antigravity" if event["event"] == "result" => &event["result"]["usage"],
            _ => &Value::Null,
        };
        if !usage.is_null() {
            let input = usage
                .get("input_tokens")
                .or_else(|| usage.get("inputTokens"))
                .or_else(|| usage.get("input"));
            let output = usage
                .get("output_tokens")
                .or_else(|| usage.get("outputTokens"))
                .or_else(|| usage.get("output"));
            result.usage = Some(json!({"prompt_tokens":input, "completion_tokens":output}));
        }
    }
    (result, errors)
}

fn config_dir(variable: &str, default: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(default))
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
fn claude_models() -> Vec<Served> {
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
fn codex_models() -> Vec<Served> {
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
fn kimi_models() -> Vec<Served> {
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
fn vibe_models() -> Vec<Served> {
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

    #[test]
    fn subscription_writers_require_account_login_and_clear_api_overrides() {
        let claude_status =
            br#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty"}"#;
        let console_status =
            br#"{"loggedIn":true,"authMethod":"console","apiProvider":"firstParty"}"#;
        assert!(subscription_active("claude", claude_status));
        assert!(!subscription_active("claude", console_status));
        assert!(!subscription_active("claude", br#"{"loggedIn":false}"#));
        assert!(subscription_active("codex", b"Logged in using ChatGPT\n"));
        assert!(!subscription_active(
            "codex",
            b"Logged in using an API key\n"
        ));
        assert_eq!(super::super::canonical("chatgpt:default"), "codex:default");

        let dir = tempfile::tempdir().unwrap();
        for (id, keys) in [
            ("claude", ["ANTHROPIC_API_KEY", "ANTHROPIC_BASE_URL"]),
            ("codex", ["OPENAI_API_KEY", "CODEX_API_KEY"]),
        ] {
            let (command, _) =
                command_for(id, Path::new(id), dir.path(), "default", "Draft", false).unwrap();
            let env = command
                .as_std()
                .get_envs()
                .collect::<std::collections::HashMap<_, _>>();
            for key in keys {
                assert_eq!(env[std::ffi::OsStr::new(key)], None);
            }
        }
    }

    #[test]
    fn cli_output_selects_assistant_text_and_classifies_sign_in() {
        let output = r#"
{"type":"item.completed","item":{"type":"reasoning","text":"ignore this"}}
{"type":"item.completed","item":{"type":"agent_message","text":"{\"text\":\"Edited.\",\"change\":\"Shortened.\"}"}}
{"type":"turn.completed","usage":{"input_tokens":36,"output_tokens":13}}
"#;
        let (result, errors) = decode("codex", output);
        assert_eq!(result.text, r#"{"text":"Edited.","change":"Shortened."}"#);
        assert_eq!(result.usage.unwrap()["completion_tokens"], 13);
        assert!(errors.is_empty());

        let (result, errors) = decode(
            "opencode",
            r#"
{"type":"text","part":{"text":"partial draft"}}
{"type":"error","error":{"message":"Not signed in. Debug token: example."}}
"#,
        );
        assert_eq!(result.text, "partial draft");
        let error = OPENCODE.failed("OpenCode CLI", &errors);
        assert_eq!(error.name, "AuthenticationError");
        assert_eq!(error.breaker_kind(), "fatal");
        assert!(error.message.contains("opencode auth login"));
        assert!(!error.message.contains("Debug token"));

        let error = MUSE.failed(
            "Muse Code",
            "run ended with Failed: model `muse-ember-1.0` does not exist or you lack access",
        );
        assert_eq!(error.name, "InvalidModel");
        assert!(error.message.contains("your account cannot use it"));
    }

    #[test]
    fn cli_drafts_are_sent_over_stdin_or_private_files() {
        let dir = tempfile::tempdir().unwrap();
        let input = "Sample draft with shell-like text $(test)\nAnother line.";
        let (command, stdin) = command_for(
            "codex",
            Path::new("/codex"),
            dir.path(),
            "gpt",
            input,
            false,
        )
        .unwrap();
        assert_eq!(stdin, input);
        assert!(!command.as_std().get_args().any(|arg| arg == input));
        let (command, stdin) = command_for(
            "muse",
            Path::new("/muse"),
            dir.path(),
            "default",
            input,
            false,
        )
        .unwrap();
        assert!(stdin.is_empty());
        assert!(
            !command
                .as_std()
                .get_args()
                .any(|arg| arg == input || arg == "--model")
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("prompt.txt")).unwrap(),
            input
        );
    }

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
