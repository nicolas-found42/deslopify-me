use crate::{Result, Site, checks::references};
use regex::Regex;
use std::{collections::BTreeSet, fs, path::Path, sync::LazyLock};

static EVENT_CALL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\.event\(\s*(?:"([a-z_][a-z_0-9]*)"|if [^{]+\{\s*"([a-z_][a-z_0-9]*)"\s*\}\s*else\s*\{\s*"([a-z_][a-z_0-9]*)"\s*\})\s*,"#).unwrap()
});
static ENV_READ: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\benv::var(?:_os)?\(\s*"([A-Z][A-Z0-9_]+)""#).unwrap());
static OUTCOME_ASSIGNMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\b(?:outcome_code\s*=|code:)\s*"([A-Z_]+)""#).unwrap());
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""([^"\r\n]+)""#).unwrap());
static CODES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"KeyCode::Char\(([^\n]*?)\)").unwrap());
static APP_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"egui::Key::(\w+)").unwrap());

pub fn check(site: &Site, problems: &mut Vec<String>) -> Result<()> {
    let read = |relative| fs::read_to_string(site.root.join(relative));
    let runner = read("rust/runner.rs")?;
    let entry = read("rust/deslop.rs")?;
    let providers = read("rust/providers.rs")?;
    let mut environment = deslopify_me::providers::PROVIDERS
        .iter()
        .flat_map(|provider| provider.env.iter().map(|env| env.to_string()))
        .collect::<BTreeSet<_>>();
    // The app reference covers app configuration and provider credentials.
    // Terminal conventions such as terminal dimensions and colors are separate.
    for scope in [
        source_function(&entry, "pub fn run("),
        source_function(&runner, "fn preferences_path("),
        source_function(&providers, "fn base("),
    ] {
        environment.extend(
            ENV_READ
                .captures_iter(scope)
                .map(|m| m[1].to_owned())
                .filter(|name| name != "TERM"),
        );
    }
    references(site, "reference/environment.md", environment, problems);

    let mut events = BTreeSet::new();
    engine_events(&site.root.join("rust/engine"), &mut events)?;
    references(site, "reference/events.md", events, problems);

    let search = read("rust/engine/search.rs")?;
    let evaluation = read("rust/battery/evaluation.rs")?;
    let terminal = read("rust/engine/search/terminal.rs")?;
    let mut outcomes = [&search, &terminal]
        .into_iter()
        .flat_map(|source| {
            OUTCOME_ASSIGNMENT
                .captures_iter(source)
                .map(|m| m[1].to_owned())
        })
        .collect::<BTreeSet<_>>();
    let status = between(&evaluation, "let status = if", ";");
    outcomes.extend(quoted(status));
    references(site, "reference/outcomes.md", outcomes, problems);

    let reserved = between(&runner, "const RUN_FILES: &[&str] = &[", "];");
    if reserved.trim().is_empty() {
        problems.push("Could not read the reserved run filenames".into());
    }
    let mut artifacts = quoted(reserved).collect::<BTreeSet<_>>();
    let preferences = source_function(&runner, "fn preferences_path(");
    artifacts.extend(
        quoted(preferences)
            .filter(|path| path.ends_with(".json"))
            .map(|path| {
                path.rsplit('/')
                    .next()
                    .expect("preferences filename")
                    .to_owned()
            }),
    );
    references(site, "reference/run-folder.md", artifacts, problems);

    let studio = read("rust/desktop/studio.rs")?;
    let watch = read("rust/observe/watch.rs")?;
    check_keys(site, &studio, &watch, problems);
    Ok(())
}

fn source_function<'a>(source: &'a str, declaration: &str) -> &'a str {
    let Some((before, after)) = source.split_once(declaration) else {
        return "";
    };
    let indent = before
        .rsplit_once('\n')
        .map_or(before, |(_, indent)| indent);
    let terminator = format!("\n{indent}}}\n");
    after
        .split_once(&terminator)
        .map_or(after, |(body, _)| body)
}

fn between<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    source
        .split_once(start)
        .and_then(|(_, tail)| tail.split_once(end))
        .map_or("", |(body, _)| body)
}

fn quoted(source: &str) -> impl Iterator<Item = String> + '_ {
    QUOTED.captures_iter(source).map(|m| m[1].to_owned())
}

fn engine_events(directory: &Path, events: &mut BTreeSet<String>) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            engine_events(&path, events)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let source = fs::read_to_string(path)?;
            for m in EVENT_CALL.captures_iter(&source) {
                events.extend(
                    m.iter()
                        .skip(1)
                        .flatten()
                        .map(|value| value.as_str().to_owned()),
                );
            }
        }
    }
    Ok(())
}

fn check_keys(site: &Site, studio: &str, watch: &str, problems: &mut Vec<String>) {
    let source = "reference/keys.md";
    let page = site.by_source(Path::new(source)).expect("keys reference");
    let app = source_function(studio, "fn keys(");
    if app.is_empty() {
        problems.push("[coverage] could not read the app's shortcut handler".into());
    }
    let mut documented = BTreeSet::new();
    for heading in &page.markdown.headings {
        let section = heading.id.split_once('-').map(|(section, _)| section);
        for name in &heading.names {
            let implemented = match section {
                Some("app") => match app_key(name) {
                    Some((key, shift)) => {
                        documented.insert(key.clone());
                        app.contains(&format!("egui::Key::{key}"))
                            && (!shift || app.contains("Modifiers::SHIFT"))
                    }
                    None => false,
                },
                Some("watch") => watch_key(watch, name),
                _ => continue,
            };
            if !implemented {
                problems.push(format!(
                    "[coverage] {source}: `{name}` has no binding for #{}",
                    heading.id
                ));
            }
        }
    }
    let bound = APP_KEY
        .captures_iter(app)
        .map(|m| m[1].to_owned())
        .collect::<BTreeSet<_>>();
    for key in bound.difference(&documented) {
        problems.push(format!(
            "[coverage] {source}: app shortcut `{key}` has no entry"
        ));
    }
}

/// The egui key a documented app shortcut names, and whether it needs Shift.
fn app_key(name: &str) -> Option<(String, bool)> {
    let mut parts = name.split('+').collect::<Vec<_>>();
    let key = parts.pop()?;
    let shift = parts.contains(&"shift");
    if !parts.iter().all(|part| matches!(*part, "cmd" | "shift")) {
        return None;
    }
    let key = match key {
        "enter" => "Enter".to_owned(),
        "period" => "Period".to_owned(),
        digit if digit.len() == 1 && digit.chars().all(|c| c.is_ascii_digit()) => {
            format!("Num{digit}")
        }
        function if function.starts_with('f') && function[1..].parse::<u8>().is_ok() => {
            function.to_uppercase()
        }
        letter if letter.len() == 1 && letter.chars().all(|c| c.is_ascii_lowercase()) => {
            letter.to_uppercase()
        }
        _ => return None,
    };
    Some((key, shift))
}

fn watch_key(watch: &str, name: &str) -> bool {
    let literal = format!("'{name}'");
    CODES.captures_iter(watch).any(|m| m[1].contains(&literal))
}
