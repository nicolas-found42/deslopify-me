mod checks;
mod coverage;
mod markup;
mod nav;
mod template;

use std::env;
use std::error::Error;
use std::fs;
use std::path::{Component, Path, PathBuf};

use markup::Markdown;

const REPO: &str = "https://github.com/nicolas-found42/deslopify-me";
const SITE: &str = "https://nicolas-found42.github.io/deslopify-me/";
const SITE_PATH: &str = "/deslopify-me/";
type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Page {
    source: &'static str,
    section: &'static str,
    url: String,
    markdown: Markdown,
    aliases: Vec<(String, String)>,
}

impl Page {
    fn title(&self) -> &str {
        self.markdown
            .headings
            .iter()
            .find(|heading| heading.level == 1)
            .map_or("", |heading| &heading.title)
    }

    fn href(&self) -> &str {
        if self.url.is_empty() { "./" } else { &self.url }
    }

    fn up(&self) -> String {
        "../".repeat(self.url.matches('/').count())
    }
}

struct Site {
    root: PathBuf,
    docs: PathBuf,
    pages: Vec<Page>,
    redirects: Vec<(String, String)>,
    battery: serde_json::Value,
}

fn absolute(path: &Path) -> PathBuf {
    if let Ok(path) = path.canonicalize() {
        return path;
    }
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            _ => result.push(component),
        }
    }
    result
}

impl Site {
    fn load(root: PathBuf) -> Result<Self> {
        let docs = root.join("docs");
        let mut redirects = Vec::new();
        let redirect_path = docs.join("redirects.txt");
        let content = if redirect_path.is_file() {
            fs::read_to_string(redirect_path)?
        } else {
            String::new()
        };
        for line in content.lines() {
            let line = line.split_once("  #").map_or(line, |(row, _)| row).trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let columns = line.split_whitespace().collect::<Vec<_>>();
            let [old, new] = columns.as_slice() else {
                return Err(format!("invalid redirect: {line}").into());
            };
            if old.starts_with('/') || old.split(['/', '#']).any(|part| part == "..") {
                return Err(format!("invalid old path: {old}").into());
            }
            redirects.push((old.to_string(), new.to_string()));
        }
        let mut pages = Vec::new();
        for &(section, sources) in nav::NAV {
            for &source in sources {
                let stem = source.strip_suffix(".md").expect("Markdown source");
                let url = if stem == "index" {
                    String::new()
                } else {
                    format!("{}/", stem.strip_suffix("/index").unwrap_or(stem))
                };
                let body = fs::read_to_string(docs.join(source))
                    .map_err(|error| format!("{source}: {error}"))?;
                let markdown = Markdown::parse(&body);
                let aliases = redirects
                    .iter()
                    .filter_map(|(old, new)| {
                        let (source, alias) = old.split_once('#')?;
                        let (target, anchor) = new.split_once('#').unwrap_or((new, ""));
                        if url != target {
                            return None;
                        }
                        let anchor = if anchor.is_empty() {
                            if url != source {
                                return None;
                            }
                            &markdown
                                .headings
                                .iter()
                                .find(|heading| heading.level == 1)?
                                .id
                        } else {
                            anchor
                        };
                        Some((alias.to_owned(), anchor.to_owned()))
                    })
                    .collect();
                pages.push(Page {
                    source,
                    section,
                    url,
                    markdown,
                    aliases,
                });
            }
        }
        let battery = serde_json::from_str(&fs::read_to_string(root.join("battery_deslop.json"))?)?;
        Ok(Self {
            root,
            docs,
            pages,
            redirects,
            battery,
        })
    }

    fn by_source(&self, source: &Path) -> Option<&Page> {
        self.pages
            .iter()
            .find(|page| Path::new(page.source) == source)
    }

    fn by_url(&self, url: &str) -> Option<&Page> {
        let url = if url == "/" { "" } else { url };
        self.pages.iter().find(|page| page.url == url)
    }

    fn target(&self, page: &Page, path: &str) -> PathBuf {
        absolute(&self.docs.join(page.source).with_file_name(path))
    }

    fn link(&self, page: &Page, href: &str) -> String {
        if href.starts_with('#')
            || href.split_once(':').is_some_and(|(scheme, _)| {
                !scheme.is_empty() && scheme.bytes().all(|c| c.is_ascii_lowercase())
            })
        {
            return href.to_owned();
        }
        let (path, fragment) = href.split_once('#').unwrap_or((href, ""));
        let target = self.target(page, path);
        let fragment = if fragment.is_empty() {
            String::new()
        } else {
            format!("#{fragment}")
        };
        if let Ok(relative) = target.strip_prefix(&self.docs) {
            let prefix = page.up();
            if relative.starts_with("assets") {
                return format!("{prefix}{}{fragment}", relative.display());
            }
            if let Some(there) = self.by_source(relative) {
                let out = format!("{prefix}{}", there.url);
                return if out.is_empty() {
                    format!("./{fragment}")
                } else {
                    format!("{out}{fragment}")
                };
            }
        }
        if let Ok(relative) = target.strip_prefix(&self.root) {
            let mode = if target.is_dir() { "tree" } else { "blob" };
            return format!("{REPO}/{mode}/main/{}{fragment}", relative.display());
        }
        href.to_owned()
    }

    fn urls(&self) -> String {
        let mut output = String::new();
        for page in &self.pages {
            output.push_str(if page.url.is_empty() { "/" } else { &page.url });
            output.push('\n');
            for heading in &page.markdown.headings {
                if heading.level > 1 {
                    output.push_str(&page.url);
                    output.push('#');
                    output.push_str(&heading.id);
                    output.push('\n');
                }
            }
        }
        output
    }

    fn build(&self, out: &Path) -> Result<()> {
        let output = absolute(&env::current_dir()?.join(out));
        // The source tree and its ancestors cannot be output directories.
        if self.root.starts_with(&output)
            || self.docs.starts_with(&output)
            || output.starts_with(&self.docs)
        {
            return Err(
                format!("output must be outside the docs source: {}", out.display()).into(),
            );
        }
        fs::create_dir_all(out)?;
        let output = out.canonicalize()?;
        if output.starts_with(&self.docs) || self.root.starts_with(&output) {
            return Err(
                format!("output must be outside the docs source: {}", out.display()).into(),
            );
        }
        copy_tree(&output, &self.docs.join("assets"), &output.join("assets"))?;
        for (index, page) in self.pages.iter().enumerate() {
            let body = page.markdown.render(self, page)?;
            let file = output.join(&page.url).join("index.html");
            write_generated(&output, &file, template::page(self, Some(index), &body))?;
        }
        for (old, new) in &self.redirects {
            if old.contains('#') {
                continue;
            }
            let file = output.join(old).join("index.html");
            write_generated(&output, &file, template::redirect(self, old, new))?;
        }
        write_generated(&output, &output.join(".nojekyll"), "")?;
        write_generated(
            &output,
            &output.join("404.html"),
            template::page(
                self,
                None,
                &format!(
                    "<h1>Page not found</h1><p><a href=\"{SITE_PATH}\">Go to the documentation home page</a> or choose a page from the navigation.</p>"
                ),
            ),
        )?;
        println!("built {} pages into {}", self.pages.len(), out.display());
        Ok(())
    }
}

fn output_directory(root: &Path, directory: &Path) -> std::io::Result<()> {
    let relative = directory
        .strip_prefix(root)
        .map_err(std::io::Error::other)?;
    let mut parent = root.to_owned();
    for component in relative.components() {
        parent.push(component);
        match fs::create_dir(&parent) {
            Ok(()) => {}
            Err(error)
                if error.kind() == std::io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(&parent)?.is_dir() => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn write_generated(root: &Path, file: &Path, content: impl AsRef<[u8]>) -> std::io::Result<()> {
    output_directory(root, file.parent().expect("generated file directory"))?;
    match fs::symlink_metadata(file) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(std::io::Error::other(format!(
                "{} is not a regular file",
                file.display()
            )));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::write(file, content)
}

fn copy_tree(root: &Path, from: &Path, to: &Path) -> std::io::Result<()> {
    output_directory(root, to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(root, &entry.path(), &dest)?;
        } else {
            write_generated(root, &dest, fs::read(entry.path())?)?;
        }
    }
    Ok(())
}

fn run() -> Result<bool> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let command = args
        .first()
        .and_then(|arg| arg.to_str())
        .unwrap_or("--help");
    if matches!(command, "-h" | "--help") {
        println!(
            "Build and check the documentation site\n\nUsage: deslop-docs <build [--out <PATH>]|check|urls [--write]>"
        );
        return Ok(true);
    }
    let site = Site::load(root)?;
    match (command, &args[1..]) {
        ("build", []) => site.build(&site.root.join("_site"))?,
        ("build", [option, path]) if option == "--out" => site.build(Path::new(path))?,
        ("check", []) => {
            let problems = checks::check(&site)?;
            if !problems.is_empty() {
                println!("{}", problems.join("\n"));
                return Ok(false);
            }
            println!("docs: all checks pass");
        }
        ("urls", [] | [_]) if args.len() == 1 || args[1] == "--write" => {
            let urls = site.urls();
            if args.len() == 2 {
                fs::write(site.docs.join("urls.txt"), &urls)?;
            }
            print!("{urls}");
        }
        _ => return Err("expected build [--out <PATH>], check, or urls [--write]".into()),
    }
    Ok(true)
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => std::process::ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
