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
static ACTION_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"'([a-z]|\[|\])'").unwrap());

pub fn check(site: &Site, problems: &mut Vec<String>) -> Result<()> {
    let read = |relative| fs::read_to_string(site.root.join(relative));
    let app = read("rust/ui.rs")?;
    let runner = read("rust/runner.rs")?;
    let dashboard = read("rust/ui/dashboard.rs")?;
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
        source_function(&app, "fn reduced_motion("),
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

    let picker = read("rust/ui/picker.rs")?;
    let watch = read("rust/observe/watch.rs")?;
    check_keys(site, &app, &dashboard, &picker, &watch, problems);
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

fn check_keys(
    site: &Site,
    app: &str,
    dashboard: &str,
    picker: &str,
    watch: &str,
    problems: &mut Vec<String>,
) {
    let source = "reference/keys.md";
    let page = site.by_source(Path::new(source)).expect("keys reference");
    let app = source_function(app, "fn key(");
    let dashboard = source_function(dashboard, "pub fn key(");
    let picker = source_function(picker, "pub fn key(");
    let run_entries = page
        .markdown
        .headings
        .iter()
        .filter(|heading| heading.id.starts_with("run-"))
        .flat_map(|heading| heading.names.iter().map(String::as_str))
        .collect::<BTreeSet<_>>();
    let action_keys = CODES
        .captures_iter(dashboard)
        .flat_map(|m| ACTION_KEY.captures_iter(m.get(1).unwrap().as_str()))
        .map(|m| match m.get(1).unwrap().as_str() {
            "[" => "left_square_bracket",
            "]" => "right_square_bracket",
            key => key,
        })
        .collect::<BTreeSet<_>>();
    for key in action_keys.difference(&run_entries) {
        problems.push(format!(
            "[coverage] {source}: run action `{key}` has no entry"
        ));
    }
    for heading in &page.markdown.headings {
        let handler = match heading.id.split_once('-').map(|(section, _)| section) {
            Some("app" | "setup" | "team") => app,
            Some("picker") => picker,
            Some("run") => dashboard,
            Some("watch") => watch,
            _ => continue,
        };
        for name in &heading.names {
            let implemented = match name.as_str() {
                "0–9" => handler.contains("is_ascii_digit()"),
                key if key
                    .strip_prefix('f')
                    .is_some_and(|number| number.parse::<u8>().is_ok()) =>
                {
                    handler.contains(&format!("KeyCode::F({})", &key[1..]))
                }
                "tab" => handler.contains("KeyCode::Tab"),
                "shift+tab" => handler.contains("KeyCode::BackTab"),
                "enter" => handler.contains("KeyCode::Enter"),
                "escape" => handler.contains("KeyCode::Esc"),
                "left" => handler.contains("KeyCode::Left"),
                "right" => handler.contains("KeyCode::Right"),
                "delete" => handler.contains("KeyCode::Delete"),
                "backspace" => handler.contains("KeyCode::Backspace"),
                control if control.starts_with("ctrl+") => {
                    let key = format!("KeyCode::Char('{}')", &control[5..]);
                    handler.match_indices(&key).any(|(index, _)| {
                        handler[index + key.len()..]
                            .trim_start()
                            .starts_with("if ctrl")
                            || handler[..index]
                                .trim_end()
                                .strip_suffix("&& key.code ==")
                                .is_some_and(|condition| {
                                    condition
                                        .trim_end()
                                        .ends_with("contains(KeyModifiers::CONTROL)")
                                })
                    })
                }
                other => {
                    let code = match other {
                        "space" => " ",
                        "left_square_bracket" => "[",
                        "right_square_bracket" => "]",
                        _ => other,
                    };
                    let literal = format!("'{code}'");
                    CODES
                        .captures_iter(handler)
                        .any(|m| m[1].contains(&literal))
                }
            };
            if !implemented {
                problems.push(format!(
                    "[coverage] {source}: `{name}` has no binding for #{}",
                    heading.id
                ));
            }
        }
    }
}
