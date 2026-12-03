//! Preferences, run validation, and ownership of a running editor thread.
use crate::{
    battery, cli, engine, json,
    providers::{self, Member},
};
use chrono::Local;
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
};

fn default_settings() -> Value {
    json!({
        "settings_version": 2,
        "team": providers::DEFAULT_WRITERS.iter().map(|s| Member::from_spec(s)).collect::<Vec<_>>(),
        "profile": "general", "audience": "source", "judge": battery::DEFAULT_JUDGE,
        "budget":1.0, "k":12, "patience":6, "tolerance":0, "polish":0,
        "max_iters":0, "time_limit":0.0, "target_grade":null, "threshold":null,
        "unit_words":220, "temp":"0.2,0.5", "allow":"", "escalate":null,
        "battery":crate::arguments::display(&crate::battery_path()), "system":null, "endless":false,
    })
}

fn preferences_path() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::home_dir().map(|home| home.join(".config")))?;
    Some(base.join("deslopify-me/settings.json"))
}

fn saved_member(row: &Value) -> Option<Value> {
    let provider = row["provider"].as_str()?;
    providers::provider(provider)?;
    let model = row["model"].as_str().filter(|s| !s.is_empty())?;
    let price = |key: &str| row[key].as_f64().filter(|n| *n >= 0.);
    Some(json!(Member {
        provider: provider.into(),
        model: model.into(),
        price_in: price("price_in"),
        price_out: price("price_out"),
        unmetered: providers::truthy(&row["unmetered"])
    }))
}

pub fn load_settings() -> Value {
    let mut result = default_settings();
    let Some(saved) = preferences_path()
        .and_then(|p| fs::read(p).ok())
        .and_then(|data| settings_document(std::str::from_utf8(&data).ok()?))
    else {
        return result;
    };
    if let Some(entries) = saved["team"].as_array() {
        let team: Vec<_> = entries.iter().filter_map(saved_member).collect();
        if !team.is_empty() {
            result["team"] = json!(team);
        }
    }
    if let Some(member) = saved_member(&saved["escalate"]) {
        result["escalate"] = member;
    }
    for key in ["profile", "audience", "judge", "temp", "allow"] {
        if saved[key].is_string() {
            result[key] = saved[key].clone();
        }
    }
    if !matches!(result["profile"].as_str(), Some("general" | "academic")) {
        result["profile"] = json!("general");
    }
    for key in ["budget", "time_limit"] {
        if let Some(n) = saved[key].as_f64().filter(|v| v.is_finite() && *v >= 0.) {
            result[key] = json!(n);
        }
    }
    if let Some(n) = saved["target_grade"]
        .as_f64()
        .filter(|v| *v > 0. && *v <= 1.)
    {
        result["target_grade"] = json!(n);
    }
    for &key in json::COUNT_FIELDS {
        if count(&saved[key]).is_some() {
            result[key] = saved[key].clone();
        }
    }
    result
}

fn settings_document(text: &str) -> Option<Value> {
    let mut fields = serde_json::Map::new();
    for (name, raw) in json::object_members(text)? {
        // Reject integers with more than 4,300 digits while reading
        // the document, even when the field itself would later be ignored.
        let digits = raw.strip_prefix('-').unwrap_or(raw);
        if digits.len() > 4300 && digits.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let value = if json::COUNT_FIELDS.contains(&name.as_str()) {
            json::count_from_token(raw).unwrap_or(Value::Null)
        } else {
            // object_members already validated the JSON. Legacy preferences can
            // contain a field whose numbers cannot fit in a native JSON Value,
            // such as an infinite budget written as 1e400. Skip that field
            // while retaining the user's other preferences.
            serde_json::from_str(raw).unwrap_or(Value::Null)
        };
        fields.insert(name, value);
    }
    Some(Value::Object(fields))
}

pub fn save_settings(settings: &Value) {
    let Some(path) = preferences_path() else {
        return;
    };
    let mut saved = default_settings();
    let fields = saved.as_object_mut().unwrap();
    for key in ["battery", "system", "endless"] {
        fields.remove(key);
    }
    for (key, value) in fields {
        if let Some(v) = settings.get(key.as_str()) {
            *value = v.clone();
        }
    }
    if let Some(parent) = path.parent()
        && fs::create_dir_all(parent).is_ok()
    {
        let _ = fs::write(path, json::dumps_counts(&saved, Some(2), true));
    }
}

pub fn temperature(input: &str) -> Result<(f64, f64), String> {
    let parsed = input
        .split_once(',')
        .and_then(|(a, b)| Some((cli::parse_float(a)?, cli::parse_float(b)?)));
    parsed.filter(|(a,b)| *a>=0. && a<=b && *b<=2.).ok_or_else(|| "Temperature needs two numbers from 0 to 2, with the lower number first. Example 0.2, 0.5.".into())
}

pub fn duration(input: &str) -> Result<f64, String> {
    let s = crate::preservation::trim(input).to_lowercase();
    let (amount, scale) = match s.chars().last() {
        Some('s') => (&s[..s.len() - 1], 1.),
        Some('m') => (&s[..s.len() - 1], 60.),
        Some('h') => (&s[..s.len() - 1], 3600.),
        _ => (s.as_str(), 1.),
    };
    let n = cli::parse_float(amount).ok_or_else(|| {
        format!(
            "cannot read {} as a duration; write 90s, 5m or 1h",
            cli::repr_arg(input)
        )
    })? * scale;
    if n.is_finite() && n >= 0. {
        Ok(n)
    } else {
        Err("a time limit cannot be negative".into())
    }
}

/// Resolve settings from the default-filled result of `cli::parse`.
/// Values equal to parser defaults and null values leave saved settings intact.
pub fn settings_from_args(args: &Value, interactive: bool) -> Result<Value, String> {
    settings_from_explicit_args(&nondefault_args(args), interactive)
}

fn nondefault_args(args: &Value) -> Value {
    let defaults = cli::parse("deslop", &[]).expect("default command arguments");
    Value::Object(
        args.as_object()
            .into_iter()
            .flatten()
            .filter(|(key, value)| {
                !value.is_null()
                    && defaults.get(key.as_str()) != Some(*value)
                    && !(key.as_str() == "escalate"
                        && value.as_str().is_some_and(|spec| spec.trim().is_empty()))
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    )
}

pub(crate) fn settings_from_explicit_args(
    args: &Value,
    interactive: bool,
) -> Result<Value, String> {
    let settings = if interactive {
        load_settings()
    } else {
        default_settings()
    };
    apply_args(settings, args)
}

fn apply_args(mut s: Value, args: &Value) -> Result<Value, String> {
    let mut overrides = HashMap::new();
    for price in args["price"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let (name, amount) = price
            .rsplit_once('=')
            .filter(|(s, _)| !s.is_empty())
            .ok_or_else(|| format!("--price {}: write SPEC=IN,OUT", cli::repr_arg(price)))?;
        overrides.insert(providers::canonical(name), providers::parse_price(amount)?);
    }
    let apply_price = |member: Member| match overrides.get(&member.spec()) {
        Some(&(input, output, unmetered)) => member.with_price(input, output, unmetered),
        None => member,
    };
    if let Some(writers) = args["writers"].as_str() {
        let names: Vec<_> = writers
            .split(',')
            .map(crate::preservation::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        s["team"] = json!(providers::resolve_members(&names, &overrides));
    } else if !overrides.is_empty() {
        s["team"] = json!(team(&s).into_iter().map(apply_price).collect::<Vec<_>>());
    }
    if let Some(spec) = args["escalate"].as_str() {
        let spec = spec.trim();
        s["escalate"] = if spec.is_empty() {
            Value::Null
        } else {
            json!(providers::resolve_members(&[spec.into()], &overrides).first())
        };
    } else if !overrides.is_empty() {
        s["escalate"] = json!(escalation(&s).map(apply_price));
    }
    for key in [
        "profile",
        "audience",
        "budget",
        "k",
        "patience",
        "tolerance",
        "polish",
        "max_iters",
        "threshold",
        "unit_words",
        "temp",
        "allow",
        "jev_model",
        "battery",
        "target_grade",
    ] {
        if let Some(value) = args.get(key) {
            s[if key == "jev_model" { "judge" } else { key }] = value.clone();
        }
    }
    if let Some(v) = args["time_limit"].as_str() {
        s["time_limit"] = json!(duration(v)?);
    }
    if let Some(path) = args["system_file"].as_str() {
        let bytes =
            fs::read(crate::arguments::path(path)).map_err(|e| crate::file_error(&e, path))?;
        let prompt = std::str::from_utf8(&bytes).map_err(|e| crate::decode_error(&bytes, e))?;
        s["system"] = json!(prompt.replace("\r\n", "\n").replace('\r', "\n"));
    }
    Ok(s)
}

fn team(s: &Value) -> Vec<Member> {
    s["team"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| serde_json::from_value(m.clone()).ok())
        .collect()
}
fn escalation(s: &Value) -> Option<Member> {
    serde_json::from_value(s["escalate"].clone()).ok()
}

// The command parser accepts arbitrary precision integers. Any nonnegative argument
// larger than the machine counter exceeds every realizable document length
// and round count, while still satisfying the minimum on startup.
pub(crate) fn count(value: &Value) -> Option<usize> {
    value
        .as_u64()
        .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
        .or_else(|| json::wide_count(value).map(|_| usize::MAX))
}

pub fn problems(s: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    let mut members = IndexMap::new();
    for m in team(s) {
        members.insert(m.spec(), m);
    }
    if members.is_empty() {
        errors.push("The team is empty: add at least one writer model.".into());
    }
    for (m, extra) in members
        .into_values()
        .map(|m| (m, false))
        .chain(escalation(s).map(|m| (m, true)))
    {
        if let Some(e) = m.problem() {
            errors.push(if extra {
                format!("Escalation writer: {e}")
            } else {
                e
            });
        } else if let Some(p) = providers::provider(&m.provider)
            && p.key().is_none()
        {
            errors.push(format!("{}: {} is not set.", m.spec(), p.env_hint()));
        }
    }
    let judge = providers::provider(providers::OPENROUTER).unwrap();
    if judge.key().is_none() {
        errors.push(format!(
            "The Jev judge needs {}, which is not set.",
            judge.env_hint()
        ));
    }
    if let Err(e) = temperature(s["temp"].as_str().unwrap_or("")) {
        errors.push(e);
    }
    if !matches!(s["profile"].as_str(), Some("general" | "academic")) {
        errors.push("Profile must be general or academic.".into());
    }
    if s["audience"]
        .as_str()
        .is_none_or(crate::preservation::is_blank)
    {
        errors.push("Audience must describe the intended reader, or use \"source\" to preserve the source audience.".into());
    }
    if s["tolerance"].as_i64() != Some(0) {
        errors.push("Every parameter is mandatory: tolerance must be 0.".into());
    }
    if !s["threshold"].is_null() {
        errors.push("A global threshold override is no longer supported. Use the versioned per-parameter floors in the battery.".into());
    }
    if !s["target_grade"].is_null()
        && !s["target_grade"]
            .as_f64()
            .is_some_and(|n| n > 0. && n <= 1.)
    {
        errors.push("The optional polishing target must be above 0 and at most 1, like 0.85; it cannot establish success.".into());
    }
    for (key, label) in [("budget", "Budget"), ("time_limit", "Time limit")] {
        if !s[key].as_f64().is_some_and(|f| f.is_finite() && f >= 0.) {
            errors.push(format!("{label} must be a finite nonnegative number."));
        }
    }
    for (key, label, minimum) in [
        ("k", "K", 1),
        ("patience", "Patience", 1),
        ("polish", "Polish", 0),
        ("max_iters", "Max iters", 0),
        ("unit_words", "Unit words", 20),
    ] {
        if !count(&s[key]).is_some_and(|i| i >= minimum) {
            errors.push(format!("{label} must be an integer of at least {minimum}."));
        }
    }
    errors
}

fn config(s: &Value, params: Vec<battery::Param>) -> Result<engine::Config, String> {
    let num = |key: &str| count(&s[key]).unwrap_or_default();
    let text = |key: &str| s[key].as_str().unwrap_or_default().to_owned();
    let endless = s["endless"] == true;
    let mut copies = IndexMap::new();
    let mut model_concurrency = IndexMap::new();
    for m in team(s) {
        *copies.entry(m.spec()).or_insert(0) += 1;
    }
    for m in team(s).into_iter().chain(escalation(s)) {
        if let Some(limit) = providers::provider(&m.provider).and_then(|p| p.concurrency) {
            model_concurrency.insert(m.spec(), limit);
        }
    }
    let (low, high) = temperature(&text("temp"))?;
    let cfg = engine::Config {
        profile: text("profile"),
        audience: text("audience"),
        k: num("k"),
        threshold: s["threshold"].as_f64(),
        budget: s["budget"].as_f64().filter(|x| *x != 0. && !endless),
        max_iters: Some(num("max_iters")).filter(|&i| i > 0 && !endless),
        time_limit: s["time_limit"].as_f64().filter(|x| *x != 0. && !endless),
        endless,
        target_grade: s["target_grade"].as_f64(),
        patience: num("patience"),
        polish: num("polish"),
        tolerance: num("tolerance"),
        writers: copies.keys().cloned().collect(),
        temp_range: vec![low, high],
        jev_model: text("judge"),
        unit_words: num("unit_words"),
        allow: text("allow")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase)
            .collect(),
        escalate: escalation(s).map(|m| m.spec()),
        copies,
        model_concurrency,
        battery: params,
        requested_counts: json::COUNT_FIELDS
            .iter()
            .filter_map(|&key| json::wide_count(&s[key]).map(|digits| (key, digits.into())))
            .collect(),
        ..Default::default()
    };
    Ok(cfg)
}

fn new_folder(root: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(root)?;
    let timestamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    for i in 0u64.. {
        let path = root.join(if i == 0 {
            timestamp.clone()
        } else {
            format!("{timestamp}-{i:04}")
        });
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

const RUN_FILES: &[&str] = &[
    "input.txt",
    "best.txt",
    "report.md",
    "evaluation.json",
    "history.json",
    "events.jsonl",
    "requests",
];

pub(crate) fn reserved_run_name(name: &str) -> bool {
    RUN_FILES
        .iter()
        .any(|reserved| focaccia::CaseFold::Full.case_eq(name, reserved))
}

fn reserve(text: &str, out_dir: Option<&Path>) -> Result<PathBuf, String> {
    let root = crate::workspace().join("runs");
    let error = |folder: &Path, e: io::Error| {
        format!(
            "Cannot write run files in {}. {}. Run {} again with --out-dir followed by a folder you can write to.",
            crate::arguments::display(folder),
            crate::os_reason(&e),
            crate::command_name()
        )
    };
    let dir = if let Some(path) = out_dir {
        fs::create_dir_all(path).map_err(|e| error(path, e))?;
        path.to_owned()
    } else {
        new_folder(&root).map_err(|e| error(&root, e))?
    };
    let in_use = || {
        format!(
            "The folder {} already has run files. Use --out-dir with a different folder to keep the earlier run.",
            crate::arguments::display(&dir)
        )
    };
    for item in fs::read_dir(&dir).map_err(|e| error(&dir, e))? {
        let item = item.map_err(|e| error(&dir, e))?;
        let file_name = item.file_name();
        let name = file_name.to_string_lossy();
        if reserved_run_name(&name) {
            return Err(in_use());
        }
    }
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(dir.join("input.txt"))
        .map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                in_use()
            } else {
                error(&dir, e)
            }
        })?;
    file.write_all(text.as_bytes())
        .map_err(|e| error(&dir, e))?;
    Ok(dir)
}

pub struct Run {
    pub state: engine::RunState,
    pub out_dir: PathBuf,
    handle: Option<thread::JoinHandle<Result<String, String>>>,
    result: Option<Result<String, String>>,
}
impl Run {
    pub fn alive(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }
    pub fn finish(&mut self) -> Result<String, String> {
        if let Some(handle) = self.handle.take() {
            self.result = Some(
                handle
                    .join()
                    .unwrap_or_else(|_| Err("Editing worker stopped unexpectedly.".into())),
            );
        }
        self.result
            .clone()
            .unwrap_or_else(|| Ok(self.state.snapshot().text))
    }
    pub fn output(&self) -> String {
        self.result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| self.state.snapshot().text)
    }
}

fn validate_run(settings: &Value, text: &str) -> Result<engine::Config, String> {
    let errors = problems(settings);
    if !errors.is_empty() {
        return Err(errors.join(" "));
    }
    if crate::preservation::is_blank(text) {
        return Err("The input is empty.".into());
    }
    let path = settings["battery"]
        .as_str()
        .map(crate::arguments::path)
        .unwrap_or_else(crate::battery_path);
    let params = if path == crate::battery_path() {
        battery::load_installed().map(std::borrow::Cow::into_owned)
    } else {
        battery::load(&path)
    }
    .map_err(|error| format!("Invalid acceptance policy: {error}"))?;
    config(settings, params).map_err(|e| format!("Invalid acceptance policy: {e}"))
}

pub(crate) fn reserve_unencodable_input(
    settings: &Value,
    text: &str,
    out_dir: Option<&Path>,
) -> Result<(), String> {
    validate_run(settings, text)?;
    // Reserve the run and its empty input file without starting a worker.
    reserve("", out_dir)?;
    Ok(())
}

pub fn start(settings: &Value, text: &str, out_dir: Option<&Path>) -> Result<Run, String> {
    let cfg = validate_run(settings, text)?;
    let dir = reserve(text, out_dir)?;
    let state = engine::RunState::new(cfg.state_metadata(), Some(dir.clone()), text);
    let worker_state = state.clone();
    let members = team(settings)
        .into_iter()
        .chain(escalation(settings))
        .collect::<Vec<_>>();
    let system = settings["system"].as_str().map(str::to_owned);
    let source = text.to_owned();
    let requests = dir.join("requests");
    let handle = thread::spawn(move || {
        let perform = || -> Result<String, engine::EngineError> {
            let rt = tokio::runtime::Runtime::new()?;
            let mut writers = IndexMap::new();
            let provider_error =
                |e: providers::ProviderError| engine::EngineError::new(e.name, e.message);
            for m in members {
                let key = providers::provider(&m.provider)
                    .and_then(|p| p.key())
                    .unwrap_or_default();
                let generator =
                    providers::ChatGenerator::for_member(&m, &key, system.as_deref(), &cfg.profile)
                        .map_err(provider_error)?;
                writers.insert(m.spec(), generator);
            }
            let judge_key = providers::provider(providers::OPENROUTER)
                .and_then(|p| p.key())
                .unwrap_or_default();
            let scorer = providers::JevScorer::new(&judge_key, &cfg.jev_model, Some(requests))
                .map_err(provider_error)?;
            let api = engine::LiveEngineApi::new(scorer, writers, cfg.battery.clone());
            rt.block_on(engine::run(&cfg, &worker_state, &api, &source))
        };
        let result = perform();
        if let Err(e) = &result {
            let snapshot = worker_state.snapshot();
            if snapshot.status != "error" {
                let message = format!("ERROR: {}: {}", e.kind, engine::prefix(&e.message, 200));
                {
                    let mut state = worker_state.lock();
                    state.status = "error".into();
                    state.phase = "error".into();
                    state.outcome_code = "INCOMPLETE".into();
                    state.outcome = message.clone();
                    state.success = false;
                    if state.text.is_empty() {
                        state.text.clone_from(&source);
                    }
                    let mut errors = state.evaluation["errors"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    errors.push(json!(message));
                    state.evaluation["passed"] = json!(false);
                    state.evaluation["status"] = json!("INCOMPLETE");
                    state.evaluation["errors"] = json!(errors);
                    state.final_validation["passed"] = json!(false);
                    state.final_validation["status"] = json!("INCOMPLETE");
                    state.final_validation["runtime_error"] = json!(message);
                }
                if let Err(report_error) = engine::write_report(&cfg, &worker_state) {
                    worker_state.lock().outcome = format!(
                        "{message} Report update also failed: {}.",
                        report_error.kind
                    );
                }
            }
        }
        result.map_err(|e| e.to_string())
    });
    Ok(Run {
        state,
        out_dir: dir,
        handle: Some(handle),
        result: None,
    })
}

pub fn deliver(run: &Run, options: &Value) -> Result<bool, String> {
    let snap = run.state.snapshot();
    let output = run.output();
    if run.alive() || !matches!(snap.status.as_str(), "done" | "stopped") || output.is_empty() {
        return Ok(false);
    }
    if let Some(path) = options["output"].as_str() {
        fs::write(crate::arguments::path(path), output.as_bytes()).map_err(|error| {
            format!(
                "Cannot write output to {}: {}",
                crate::arguments::backslash_replace(path),
                crate::os_reason(&error)
            )
        })?;
    }
    if options["copy"] == true {
        crate::output::print_stderr(format_args!(
            "{}",
            if crate::clipboard::write(&output) {
                "copied to the clipboard"
            } else {
                "no clipboard tool found; result not copied"
            }
        ));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_filled_library_args_keep_saved_values_and_ignore_nulls() {
        let args = ["--k=3", "--escalate", " "].map(str::to_owned);
        let mut args = cli::parse("deslop", &args).unwrap();
        args["budget"] = Value::Null;
        args["patience"] = Value::Null;

        let mut saved = default_settings();
        saved["profile"] = json!("academic");
        saved["budget"] = json!(0.35);
        saved["patience"] = json!(9);
        saved["target_grade"] = json!(0.9);
        saved["escalate"] = json!(Member::from_spec("saved-fallback"));
        let mut expected = saved.clone();
        expected["k"] = json!(3);

        assert_eq!(
            apply_args(saved, &nondefault_args(&args)).unwrap(),
            expected
        );
        let mut expected = default_settings();
        expected["k"] = json!(3);
        assert_eq!(settings_from_args(&args, false).unwrap(), expected);
    }

    #[test]
    fn explicitly_supplied_defaults_replace_saved_run_settings() {
        let mut saved = default_settings();
        saved["profile"] = json!("academic");
        saved["allow"] = json!("robust");
        saved["judge"] = json!("saved-judge");
        saved["max_iters"] = json!(10);
        saved["k"] = json!(7);
        saved["team"] = json!([Member::from_spec("saved-writer")]);
        saved["escalate"] = json!(Member::from_spec("saved-fallback"));

        let writers = providers::DEFAULT_WRITERS.join(",");
        let args = [
            "--profile=general",
            "--allow=",
            "--max-rounds=0",
            "--writers",
            &writers,
            "--escalate=",
        ]
        .map(str::to_owned);
        let args = cli::parse_explicit("deslop", &args).unwrap();
        let settings = apply_args(saved, &args).unwrap();

        assert_eq!(settings["profile"], "general");
        assert_eq!(settings["allow"], "");
        assert_eq!(settings["max_iters"], 0);
        assert_eq!(settings["team"], default_settings()["team"]);
        assert!(settings["escalate"].is_null());
        assert_eq!(settings["judge"], "saved-judge");
        assert_eq!(settings["k"], 7);
    }

    #[test]
    fn price_overrides_keep_the_saved_team_and_fallback() {
        let writer = Member::from_spec("groq:custom-writer");
        let fallback = Member::from_spec("groq:custom-fallback");
        let mut saved = default_settings();
        saved["team"] = json!([writer.clone(), writer.clone()]);
        saved["escalate"] = json!(fallback);

        let args = [
            "--price",
            "groq:custom-writer=skip",
            "--price=groq:custom-fallback=free",
        ]
        .map(str::to_owned);
        let args = cli::parse_explicit("deslop", &args).unwrap();
        let settings = apply_args(saved, &args).unwrap();

        let writer = writer.with_price(None, None, true);
        assert_eq!(team(&settings), vec![writer.clone(), writer]);
        assert_eq!(
            escalation(&settings),
            Some(fallback.with_price(Some(0.0), Some(0.0), false))
        );
    }

    #[test]
    fn preferences_keep_huge_counts_as_exact_json_integers() {
        let large = format!("1{}23", "0".repeat(350));
        let source = format!(
            r#"{{"k": {large}, "patience": "{large}", "polish": -0, "unit_words": 140, "known": {{"unit_words": "ordinary text"}}}}"#
        );
        let mut saved = settings_document(&source).unwrap();
        assert_eq!(saved["k"], large);
        assert_eq!(count(&saved["k"]), Some(usize::MAX));
        assert_eq!(saved["patience"], Value::Null);
        assert_eq!(saved["polish"], 0);
        assert_eq!(saved["unit_words"], 140);
        assert_eq!(saved["known"]["unit_words"], "ordinary text");
        saved.as_object_mut().unwrap().remove("patience");
        assert!(json::dumps_counts(&saved, None, true).contains(&format!("\"k\": {large},")));
        assert!(settings_document(r#"{"k": 01}"#).is_none());
        let prefs = settings_document(&format!(
            r#"{{"audience":"team","budget":1e400,"extra":{{"number":{large}}}}}"#
        ))
        .unwrap();
        assert_eq!(prefs["audience"], "team");
        assert_eq!(prefs["budget"], Value::Null);
        assert!(settings_document(&format!(r#"{{"k":{}}}"#, "9".repeat(4301))).is_none());

        let mut settings = default_settings();
        settings["max_iters"] = json!(large);
        settings["unit_words"] = json!(large);
        let cfg = config(&settings, battery::installed().to_vec()).unwrap();
        assert_eq!(cfg.max_iters, Some(usize::MAX));
        assert_eq!(cfg.state_metadata()["max_iters"], large);
        assert_eq!(cfg.count_text("unit_words", cfg.unit_words), large);
    }

    #[test]
    fn concurrent_starts_preserve_the_winning_input_and_unrelated_files() {
        let folder = env::temp_dir().join(format!("deslop-reserve-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("notes.md"), b"keep").unwrap();
        let barrier = std::sync::Barrier::new(2);
        let inputs = ["First draft.", "Second draft."];
        let outcomes = thread::scope(|scope| {
            let jobs = inputs.map(|text| {
                scope.spawn(|| {
                    barrier.wait();
                    reserve(text, Some(&folder))
                })
            });
            jobs.map(|job| job.join().unwrap())
        });
        let input = fs::read_to_string(folder.join("input.txt")).unwrap();
        let note = fs::read(folder.join("notes.md")).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(note, b"keep");
        assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
        for (text, outcome) in inputs.into_iter().zip(outcomes) {
            match outcome {
                Ok(path) => {
                    assert_eq!(input, text);
                    assert_eq!(path, folder);
                }
                Err(message) => assert!(message.contains("already has run files")),
            }
        }
    }

    #[test]
    fn reserve_keeps_existing_run_files_under_unicode_casefold() {
        let folder = std::env::temp_dir().join(format!("deslop-reserve-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(folder.join("Requeſts")).unwrap();
        let result = reserve(
            "draft
",
            Some(&folder),
        );
        let files: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|item| item.unwrap().file_name())
            .collect();
        fs::remove_dir_all(folder).unwrap();
        assert!(result.unwrap_err().contains("already has run files"));
        assert_eq!(files, ["Requeſts"]);
    }
}
