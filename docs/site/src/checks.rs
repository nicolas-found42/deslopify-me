use crate::{Page, Result, SITE, Site, markup::unfolded};
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
    sync::LazyLock,
};

const TOOLS: &[(&str, &[&str])] = &[
    ("deslop-observe", &["observe"]),
    ("deslop-bench", &["bench"]),
    (
        "deslop-calibrate",
        &["calibration", "calibration_prepare", "calibration_plan"],
    ),
    ("deslop-make-battery", &["make_battery"]),
    ("deslop-corpus-floors", &["corpus_floors"]),
];

static SHELL_BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s(?:&&|\|\||;)\s").unwrap());
static CONTINUATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\\n\s*").unwrap());
static REDIRECTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+\d?>>?\s*\S+").unwrap());
const SHELL: &[&str] = &[
    "cargo", "git", "cd", "export", "gh", "pbpaste", "pbcopy", "open", "cat", "ls", "mkdir",
    "brew", "curl", "echo", "read", "sh", "bash", "rustup",
];

pub fn check(site: &Site) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    check_navigation(site, &site.docs, &mut problems)?;
    check_links(site, &mut problems);
    check_redirects(site, &mut problems)?;
    check_crosslinks(site, &mut problems);
    let commands: Value = serde_json::from_str(&fs::read_to_string(
        site.root.join("rust/resources/commands.json"),
    )?)?;
    check_coverage(site, &commands, &mut problems)?;
    crate::coverage::check(site, &mut problems)?;
    check_examples(site, &commands, &mut problems);
    problems.sort();
    Ok(problems)
}

fn check_navigation(site: &Site, directory: &Path, problems: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let relative = path.strip_prefix(&site.docs).expect("documentation path");
        if ["notes", "assets", "site"]
            .iter()
            .any(|dir| relative.starts_with(dir))
        {
            continue;
        }
        if entry.file_type()?.is_dir() {
            check_navigation(site, &path, problems)?;
        } else if path.extension().is_some_and(|ext| ext == "md") {
            match site.by_source(relative) {
                Some(page) if page.title().is_empty() => problems.push(format!(
                    "[links] {}: page has no `# Title`",
                    relative.display()
                )),
                None => problems.push(format!(
                    "[links] {}: page is not in navigation",
                    relative.display()
                )),
                _ => {}
            }
        }
    }
    Ok(())
}

fn split_link(href: &str) -> (&str, &str) {
    href.split_once('#').unwrap_or((href, ""))
}

fn check_links(site: &Site, problems: &mut Vec<String>) {
    for page in &site.pages {
        for link in &page.markdown.links {
            let href = &link.href;
            let where_ = format!("[links] {}:{}", page.source, link.line);
            if href.starts_with(SITE) {
                problems.push(format!(
                    "{where_}: link to the site with a relative .md link, not {href}"
                ));
            }
            if ["http:", "https:", "mailto:"]
                .iter()
                .any(|scheme| href.starts_with(scheme))
            {
                continue;
            }
            let (path, fragment) = split_link(href);
            let target = if path.is_empty() {
                Some(page)
            } else {
                let target = site.target(page, path);
                let relative = target.strip_prefix(&site.docs).ok();
                let there = relative.and_then(|rel| site.by_source(rel));
                if !target.exists() {
                    problems.push(format!("{where_}: `{href}` points to nothing"));
                } else if there.is_none()
                    && target.extension().is_some_and(|ext| ext == "md")
                    && relative
                        .is_some_and(|rel| !rel.starts_with("notes") && !rel.starts_with("assets"))
                {
                    problems.push(format!(
                        "{where_}: `{href}` is a docs page that is not in the site navigation"
                    ));
                }
                there
            };
            if let Some(target) = target
                && !fragment.is_empty()
                && !target.markdown.headings.iter().any(|h| h.id == fragment)
                && !target.aliases.iter().any(|(old, _)| old == fragment)
            {
                problems.push(format!(
                    "{where_}: `{href}`: no heading `#{fragment}` on {}",
                    target.source
                ));
            }
        }
    }
}

fn check_redirects(site: &Site, problems: &mut Vec<String>) -> Result<()> {
    let committed = fs::read_to_string(site.docs.join("urls.txt"))?;
    let committed = committed.split_whitespace().collect::<BTreeSet<_>>();
    let urls = site.urls();
    let current = urls.lines().collect::<BTreeSet<_>>();
    for old in committed.difference(&current) {
        if !site.redirects.iter().any(|(source, _)| source == old) {
            problems.push(format!("[redirects] docs/urls.txt: `{old}` left the site: add `{old} <new home>` to docs/redirects.txt"));
        }
    }
    for new in current.difference(&committed) {
        problems.push(format!("[redirects] docs/urls.txt: `{new}` is not in the URL list: run the docs `urls --write` command"));
    }
    for (old, new) in &site.redirects {
        let (url, fragment) = split_link(new);
        if site.by_url(url).is_none_or(|page| {
            !fragment.is_empty() && !page.markdown.headings.iter().any(|h| h.id == fragment)
        }) {
            problems.push(format!(
                "[redirects] docs/redirects.txt: `{old}` redirects to `{new}`, which does not exist"
            ));
        }
    }
    Ok(())
}

fn check_crosslinks(site: &Site, problems: &mut Vec<String>) {
    let mut entries = HashMap::<&str, Vec<(&Page, &str)>>::new();
    for page in &site.pages {
        if page.source.starts_with("reference/") {
            for heading in &page.markdown.headings {
                for name in &heading.names {
                    if name.chars().count() >= 3 {
                        entries.entry(name).or_default().push((page, &heading.id));
                    }
                }
            }
        }
    }
    for page in &site.pages {
        if ["quick-start/", "learn/", "guides/"]
            .iter()
            .any(|prefix| page.source.starts_with(prefix))
        {
            for mention in &page.markdown.mentions {
                let command = mention
                    .code
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .split('=')
                    .next()
                    .unwrap_or("");
                let unique = |name| entries.get(name).filter(|entries| entries.len() == 1);
                let entry = unique(mention.code.as_str()).or_else(|| unique(command));
                let Some([(there, anchor)]) = entry.map(Vec::as_slice) else {
                    continue;
                };
                let correct = mention.href.as_deref().is_some_and(|href| {
                    let (path, fragment) = split_link(href);
                    fragment == *anchor
                        && if path.is_empty() {
                            page.source == there.source
                        } else {
                            site.target(page, path) == site.docs.join(there.source)
                        }
                });
                if !correct {
                    problems.push(format!(
                        "[cross-links] {}:{}: `{}` must link to {}#{anchor}",
                        page.source, mention.line, mention.code, there.source
                    ));
                }
            }
        }
        if page.source.starts_with("reference/")
            && page.source != "reference/glossary.md"
            && let Ok(text) = fs::read_to_string(site.docs.join(page.source))
        {
            let mut entry: Option<(&str, bool)> = None;
            for line in text.lines().chain(["## End"]) {
                if line.starts_with("## ") || line.starts_with("### ") || line.starts_with("#### ")
                {
                    if let Some((title, false)) = entry.take() {
                        problems.push(format!(
                            "[cross-links] {}: entry {title} has no link to Learn",
                            page.source
                        ));
                    }
                    let title = line.trim_start_matches('#').trim_start();
                    if title.starts_with('`') {
                        entry = Some((title, false));
                    }
                } else if line.contains("../learn/")
                    && let Some((_, has_link)) = &mut entry
                {
                    *has_link = true;
                }
            }
        }
    }
}

pub(super) fn references(
    site: &Site,
    source: &str,
    expected: BTreeSet<String>,
    problems: &mut Vec<String>,
) {
    let page = site.by_source(Path::new(source)).expect("reference page");
    let documented = page
        .markdown
        .headings
        .iter()
        .flat_map(|h| h.names.iter().cloned())
        .collect::<BTreeSet<_>>();
    for missing in expected.difference(&documented) {
        problems.push(format!("[coverage] {source}: `{missing}` has no entry"));
    }
    for stale in documented.difference(&expected) {
        problems.push(format!(
            "[coverage] {source}: entry `{stale}` names nothing the code exposes"
        ));
    }
}

fn flags(parser: &Value, prefix: &str, root: bool, out: &mut BTreeSet<String>) {
    for action in parser["actions"].as_array().into_iter().flatten() {
        let options = action["options"].as_array().expect("command options");
        let dest = action["dest"].as_str().expect("argument name");
        if action["kind"] == "Help" || action["kind"] == "SubParsers" {
            continue;
        }
        let name = if root && dest == "max_iters" {
            "--max-rounds".to_owned()
        } else if let Some(name) = options
            .iter()
            .filter_map(Value::as_str)
            .max_by_key(|option| option.len())
        {
            name.to_owned()
        } else if root {
            dest.to_owned()
        } else {
            dest.to_uppercase()
        };
        out.insert(format!("{prefix}{name}"));
    }
    for (name, parser) in parser["children"].as_object().into_iter().flatten() {
        let child = format!("{prefix}{name}");
        out.insert(child.clone());
        flags(parser, &format!("{child} "), false, out);
    }
}

fn check_coverage(site: &Site, commands: &Value, problems: &mut Vec<String>) -> Result<()> {
    let mut cli = BTreeSet::new();
    flags(&commands["deslop"], "", true, &mut cli);
    references(site, "reference/cli.md", cli, problems);
    let mut tools = BTreeSet::new();
    for &(binary, parsers) in TOOLS {
        for parser in parsers {
            flags(&commands[parser], &format!("{binary} "), false, &mut tools);
        }
    }
    references(site, "reference/tools.md", tools, problems);
    references(
        site,
        "reference/providers.md",
        deslopify_me::providers::PROVIDERS
            .iter()
            .map(|provider| provider.id.to_owned())
            .collect(),
        problems,
    );
    let parameters = site.battery["parameters"]
        .as_array()
        .expect("compiled parameters");
    references(
        site,
        "reference/parameters.md",
        parameters
            .iter()
            .map(|parameter| parameter["id"].as_str().unwrap().to_owned())
            .collect(),
        problems,
    );
    let source = "reference/parameters.md";
    let docs = fs::read_to_string(site.docs.join(source))?;
    for parameter in parameters {
        let id = parameter["id"].as_str().unwrap();
        let section = docs
            .split("\n### ")
            .find(|section| section.starts_with(&format!("`{id}`")))
            .unwrap_or("");
        let question = parameter["q"].as_str().unwrap();
        let floor = parameter["threshold"].as_f64().expect("compiled floor");
        if !section.contains(question) {
            problems.push(format!(
                "[coverage] {source}: `{id}` must quote the current question: {question:?}"
            ));
        }
        if !section.is_empty() && !section.contains(&format!("{floor:.2}")) {
            problems.push(format!(
                "[coverage] {source}: `{id}` must state the current floor {floor:.2}"
            ));
        }
    }
    Ok(())
}

fn check_examples(site: &Site, commands: &Value, problems: &mut Vec<String>) {
    for page in &site.pages {
        for example in &page.markdown.examples {
            let source = format!("[examples] {}:{}", page.source, example.line);
            let language = example.language.as_str();
            let body = example
                .content
                .lines()
                .map(|line| unfolded(line).unwrap_or(line))
                .collect::<Vec<_>>()
                .join("\n");
            match language {
                "text" | "console" | "output" => {}
                "json" | "jsonl" => {
                    let lines: Vec<_> = if language == "json" {
                        vec![body.as_str()]
                    } else {
                        body.lines()
                            .filter(|line| !line.trim().is_empty())
                            .collect()
                    };
                    for line in lines {
                        if let Err(error) = serde_json::from_str::<Value>(line) {
                            problems.push(format!("{source}: invalid {language}: {error}"));
                        }
                    }
                }
                "sh" | "bash" => {
                    let joined = CONTINUATION.replace_all(&body, " ");
                    for line in joined
                        .lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty() && !line.starts_with('#'))
                    {
                        let command = line.split_once(" #").map_or(line, |(command, _)| command);
                        for part in SHELL_BREAK
                            .split(command)
                            .flat_map(|part| part.split(" | "))
                        {
                            let stripped = REDIRECTION.replace_all(part, "");
                            match shlex::split(&stripped) {
                                Some(words) if !words.is_empty() => {
                                    check_command(site, commands, &words, &source, problems)
                                }
                                Some(_) => {}
                                None => problems.push(format!("{source}: cannot split `{part}`")),
                            }
                        }
                    }
                }
                "" => problems.push(format!(
                    "{source}: code block without a language; mark output as `text`"
                )),
                _ => problems.push(format!("{source}: no checker for `{language}` blocks")),
            }
        }
    }
}

fn check_command(
    site: &Site,
    commands: &Value,
    words: &[String],
    where_: &str,
    problems: &mut Vec<String>,
) {
    let (raw, args) = if words[0] == "cargo" && words.get(1).is_some_and(|word| word == "run") {
        let Some(binary) = words
            .windows(2)
            .find(|option| option[0] == "--bin")
            .map(|option| option[1].as_str())
        else {
            return;
        };
        let args = words
            .iter()
            .position(|word| word == "--")
            .map_or(&[][..], |split| &words[split + 1..]);
        (binary, args)
    } else {
        (words[0].as_str(), &words[1..])
    };
    let binary = raw.rsplit('/').next().unwrap_or(raw);
    let name = TOOLS
        .iter()
        .find(|(name, _)| binary == *name)
        .map_or(binary, |(_, parsers)| parsers[0]);
    if !commands[name].is_null() {
        if !args
            .iter()
            .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
            && deslopify_me::cli::parse(name, args).is_err()
        {
            problems.push(format!("{where_}: `{}` does not parse", words.join(" ")));
        }
    } else if raw.starts_with("./")
        && !site.root.join(raw).is_file()
        && !raw.starts_with("./target/")
    {
        problems.push(format!("{where_}: `{raw}` is not a checkout entry point"));
    } else if !raw.starts_with("./") && !SHELL.contains(&raw) {
        problems.push(format!("{where_}: unknown command `{raw}`"));
    }
}
