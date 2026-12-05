use crate::{Page, Result, Site};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd, html};
use regex::{Captures, Regex};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read},
    path::Path,
    sync::LazyLock,
};

static ATX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[ ]{0,3}#{1,6}[\t ]+").unwrap());
static CLOSING_ATX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\t ]+#+[\t ]*$").unwrap());
static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\{#[^}\s]+\}\s*$").unwrap());
static RAW_LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(href|src)="([^"]+)""#).unwrap());
static SVG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<p><img src="([^"]+\.svg)" alt="([^"]*)"\s*/?></p>\n?"#).unwrap()
});
static XML_DECLARATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^<\?xml[^>]*>\s*").unwrap());
static IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<img src="([^"]+)""#).unwrap());

#[derive(Default)]
pub struct Heading {
    pub level: usize,
    pub id: String,
    pub title: String,
    pub names: Vec<String>,
}

pub struct Link {
    pub href: String,
    pub line: usize,
}

pub struct Mention {
    pub code: String,
    pub href: Option<String>,
    pub line: usize,
}

pub struct Example {
    pub language: String,
    pub content: String,
    pub line: usize,
}

pub struct Markdown {
    body: String,
    pub headings: Vec<Heading>,
    pub links: Vec<Link>,
    pub mentions: Vec<Mention>,
    pub examples: Vec<Example>,
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

fn slug(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|&c| c.is_alphanumeric() || c.is_whitespace() || "_+.-".contains(c))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_HEADING_ATTRIBUTES
}

fn containers(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut fence = None;
    let mut open = Vec::new();
    for line in text.split_inclusive('\n') {
        let left = line.trim_start_matches(' ');
        if line.len() - left.len() < 4
            && let Some(symbol @ ('`' | '~')) = left.chars().next()
        {
            let marks = left.chars().take_while(|&c| c == symbol).count();
            if marks >= 3 {
                match fence {
                    None => fence = Some((symbol, marks)),
                    Some((opening, count))
                        if opening == symbol
                            && marks >= count
                            && left[marks..].trim().is_empty() =>
                    {
                        fence = None
                    }
                    _ => {}
                }
            }
        }
        if fence.is_none()
            && let Some(control) = left.trim().strip_prefix(":::")
        {
            let control = control.trim();
            if let Some(title) = control
                .strip_prefix("aside")
                .filter(|tail| tail.is_empty() || tail.starts_with(' '))
            {
                let title = title.trim();
                output.push_str(&format!(
                    "<details class=\"aside\"><summary>{}</summary>\n\n",
                    escape(if title.is_empty() { "More" } else { title })
                ));
                open.push("</details>");
                continue;
            }
            if control == "note" {
                output.push_str("<div class=\"note\">\n\n");
                open.push("</div>");
                continue;
            }
            if control.is_empty()
                && let Some(close) = open.pop()
            {
                output.push_str("\n");
                output.push_str(close);
                output.push_str("\n\n");
                continue;
            }
        }
        output.push_str(line);
    }
    output
}

impl Markdown {
    pub fn parse(text: &str) -> Self {
        let mut markdown = Self {
            body: containers(text),
            headings: Vec::new(),
            links: Vec::new(),
            mentions: Vec::new(),
            examples: Vec::new(),
        };
        let mut used = HashSet::new();
        let mut heading = None;
        let mut link = None;
        let mut example: Option<Example> = None;
        for (event, range) in Parser::new_ext(&markdown.body, options()).into_offset_iter() {
            let line = || {
                markdown.body.as_bytes()[..range.start]
                    .iter()
                    .filter(|&&c| c == b'\n')
                    .count()
                    + 1
            };
            match event {
                Event::Start(Tag::Heading { level, id, .. }) => {
                    let raw = markdown.body[range.clone()]
                        .lines()
                        .next()
                        .unwrap_or("")
                        .trim();
                    let raw = ATX.replace(raw, "");
                    let raw = CLOSING_ATX.replace(&raw, "");
                    let raw = ATTRIBUTE.replace(&raw, "");
                    heading = Some((
                        Heading {
                            level: level as usize,
                            id: id.map(|s| s.to_string()).unwrap_or_default(),
                            title: raw.replace('`', "").trim().to_owned(),
                            names: Vec::new(),
                        },
                        true,
                    ));
                }
                Event::Code(text) => {
                    if let Some((h, _)) = &mut heading {
                        h.names.push(text.to_string());
                    } else {
                        markdown.mentions.push(Mention {
                            code: text.to_string(),
                            href: link.clone(),
                            line: line(),
                        });
                    }
                }
                Event::Text(text) => {
                    if let Some((_, only_code)) = &mut heading {
                        *only_code &= text.trim_matches([' ', ',', '/']).is_empty();
                    }
                    if let Some(block) = &mut example {
                        block.content.push_str(&text);
                    }
                }
                Event::End(TagEnd::Heading(_)) => {
                    let (mut heading, only_code) = heading.take().expect("heading start");
                    if !only_code {
                        heading.names.clear();
                    }
                    let base = if !heading.id.is_empty() {
                        heading.id.clone()
                    } else if let [name] = heading.names.as_slice() {
                        name.split_whitespace().collect::<Vec<_>>().join("-")
                    } else {
                        slug(&heading.title)
                    };
                    heading.id = base.clone();
                    let mut index = 2;
                    while !used.insert(heading.id.clone()) {
                        heading.id = format!("{base}-{index}");
                        index += 1;
                    }
                    markdown.headings.push(heading);
                }
                Event::Start(Tag::Link { dest_url, .. }) => {
                    link = Some(dest_url.to_string());
                    markdown.links.push(Link {
                        href: dest_url.to_string(),
                        line: line(),
                    });
                }
                Event::Start(Tag::Image { dest_url, .. }) => markdown.links.push(Link {
                    href: dest_url.to_string(),
                    line: line(),
                }),
                Event::End(TagEnd::Link) => link = None,
                Event::Start(Tag::CodeBlock(kind)) => {
                    let language = match kind {
                        CodeBlockKind::Fenced(name) => {
                            name.split_whitespace().next().unwrap_or("").to_owned()
                        }
                        CodeBlockKind::Indented => String::new(),
                    };
                    example = Some(Example {
                        language,
                        content: String::new(),
                        line: line(),
                    });
                }
                Event::End(TagEnd::CodeBlock) => markdown
                    .examples
                    .push(example.take().expect("code block start")),
                Event::Html(html) | Event::InlineHtml(html) => {
                    for link in RAW_LINK
                        .captures_iter(&html)
                        .filter(|link| &link[1] == "href")
                    {
                        markdown.links.push(Link {
                            href: link[2].to_owned(),
                            line: line(),
                        });
                    }
                }
                Event::Start(_) => {
                    if let Some((_, only_code)) = &mut heading {
                        *only_code = false;
                    }
                }
                _ => {}
            }
        }
        markdown
    }

    pub fn render(&self, site: &Site, page: &Page) -> Result<String> {
        let mut events = Vec::new();
        let mut headings = self.headings.iter();
        let mut current = None;
        let mut section = page.title();
        let mut blocks = self.examples.iter().enumerate();
        let mut images = HashMap::new();
        let mut in_block = false;
        for event in Parser::new_ext(&self.body, options()) {
            match event {
                Event::Start(Tag::Heading { .. }) => {
                    let heading = headings.next().expect("parsed heading");
                    current = Some(heading);
                    let id = escape(&heading.id);
                    for (alias, target) in &page.aliases {
                        if target == &heading.id {
                            events.push(Event::Html(
                                format!("<span class=\"alias\" id=\"{}\"></span>", escape(alias))
                                    .into(),
                            ));
                        }
                    }
                    events.push(Event::Html(
                        format!("<h{} id=\"{id}\">", heading.level).into(),
                    ));
                }
                Event::End(TagEnd::Heading(_)) => {
                    let heading = current.take().expect("heading start");
                    section = &heading.title;
                    events.push(Event::Html(format!(" <a class=\"anchor\" href=\"#{}\" aria-label=\"Link to {}\">#</a></h{}>\n", escape(&heading.id), escape(&heading.title), heading.level).into()));
                    if heading.level == 1 {
                        events.push(Event::Html(crate::template::compact_toc(page).into()));
                    }
                }
                Event::Start(Tag::Link {
                    dest_url, title, ..
                }) => {
                    let href = site.link(page, &dest_url);
                    let title = if title.is_empty() {
                        String::new()
                    } else {
                        format!(" title=\"{}\"", escape(&title))
                    };
                    events.push(Event::InlineHtml(
                        format!("<a href=\"{}\"{title}>", escape(&href)).into(),
                    ));
                }
                Event::End(TagEnd::Link) => {
                    events.push(Event::InlineHtml("</a>".into()));
                }
                Event::Start(Tag::Image {
                    dest_url,
                    title,
                    link_type,
                    id,
                }) => {
                    let target = site.target(page, &dest_url);
                    if target.starts_with(site.docs.join("assets"))
                        && target.extension().is_some_and(|ext| ext == "png")
                    {
                        let (width, height) = png_dimensions(&target)?;
                        let href = escape(&site.link(page, &dest_url));
                        let loading = if page.url.is_empty() {
                            ""
                        } else {
                            " loading=\"lazy\""
                        };
                        let attrs = format!(
                            "width=\"{width}\" height=\"{height}\"{loading} decoding=\"async\""
                        );
                        images.insert(href, attrs);
                    }
                    // Local SVG figures still use their source path for inlining.
                    let dest_url = if target.extension().is_some_and(|ext| ext == "svg")
                        && target.starts_with(&site.docs)
                    {
                        dest_url
                    } else {
                        site.link(page, &dest_url).into()
                    };
                    events.push(Event::Start(Tag::Image {
                        dest_url,
                        title,
                        link_type,
                        id,
                    }));
                }
                Event::Start(Tag::Table(_)) => {
                    events.push(Event::Html(
                        format!(
                            "<div class=\"table\" role=\"group\" aria-label=\"Table in {}\">",
                            escape(section)
                        )
                        .into(),
                    ));
                    events.push(event);
                }
                Event::End(TagEnd::Table) => {
                    events.push(event);
                    events.push(Event::Html("</div>\n".into()));
                }
                Event::Start(Tag::CodeBlock(_)) => {
                    in_block = true;
                    let (index, example) = blocks.next().expect("parsed example");
                    events.push(Event::Html(code(example, index + 1).into()));
                }
                Event::End(TagEnd::CodeBlock) => in_block = false,
                Event::Html(raw) if !in_block => {
                    let rewritten = RAW_LINK.replace_all(&raw, |m: &Captures<'_>| {
                        format!("{}=\"{}\"", &m[1], site.link(page, &m[2]))
                    });
                    events.push(Event::Html(rewritten.into_owned().into()));
                }
                _ if !in_block => events.push(event),
                _ => {}
            }
        }
        let mut rendered = String::new();
        html::push_html(&mut rendered, events.into_iter());
        let mut output = String::new();
        let mut last = 0;
        for found in SVG.captures_iter(&rendered) {
            let full = found.get(0).unwrap();
            let target = site.target(page, &found[1]);
            if !target.starts_with(&site.docs) || !target.is_file() {
                continue;
            }
            let alt = &found[2];
            let svg = fs::read_to_string(target)?;
            let svg = XML_DECLARATION.replace(&svg, "").replacen(
                "<svg ",
                &format!("<svg role=\"img\" aria-label=\"{alt}\" "),
                1,
            );
            output.push_str(&rendered[last..full.start()]);
            output.push_str(&format!(
                "<figure class=\"shot\">{svg}<figcaption>{alt}</figcaption></figure>\n"
            ));
            last = full.end();
        }
        output.push_str(&rendered[last..]);
        Ok(IMAGE
            .replace_all(&output, |image: &Captures<'_>| {
                images.get(&image[1]).map_or_else(
                    || image[0].to_owned(),
                    |attrs| format!("{} {attrs}", &image[0]),
                )
            })
            .into_owned())
    }
}

fn png_dimensions(path: &Path) -> io::Result<(u32, u32)> {
    let mut header = [0; 24];
    fs::File::open(path)?.read_exact(&mut header)?;
    if &header[..16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} has an invalid PNG header", path.display()),
        ));
    }
    let width = u32::from_be_bytes(header[16..20].try_into().expect("PNG width"));
    let height = u32::from_be_bytes(header[20..24].try_into().expect("PNG height"));
    Ok((width, height))
}

pub fn unfolded(line: &str) -> Option<&str> {
    line.strip_prefix("~ ")
        .or_else(|| (line == "~").then_some(""))
}

fn code(example: &Example, index: usize) -> String {
    let body = example.content.trim_end_matches('\n');
    let mut folded = 0;
    let mut rows = Vec::new();
    let mut copy = Vec::new();
    for line in body.split('\n') {
        if let Some(line) = unfolded(line) {
            folded += 1;
            rows.push(format!(
                "<span class=\"fold-line\">{}\n</span>",
                escape(line)
            ));
            copy.push(line);
        } else {
            rows.push(format!("{}\n", escape(line)));
            copy.push(line);
        }
    }
    let toggle = if folded == 0 {
        String::new()
    } else {
        format!(
            "<button class=\"fold-toggle\" type=\"button\" aria-expanded=\"false\" aria-controls=\"code-{index}\" hidden>{folded} folded line{}</button>",
            if folded == 1 { "" } else { "s" }
        )
    };
    let language = if example.language.is_empty() {
        "Code"
    } else {
        &example.language
    };
    format!(
        "<div class=\"code\"><div class=\"code-head\"><span class=\"code-language\">{}</span>{toggle}<button class=\"copy\" type=\"button\" data-copy=\"{}\" hidden>Copy code</button></div><p class=\"code-status\" role=\"status\"></p><pre id=\"code-{index}\"><code>{}</code></pre></div>",
        escape(language),
        escape(copy.join("\n").trim_matches('\n')),
        rows.concat()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshots_resolve_from_nested_published_routes() -> Result<()> {
        let site = Site::load(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .canonicalize()?,
        )?;
        let page = site.by_source(Path::new("quick-start/app.md")).unwrap();
        let html = page.markdown.render(&site, page)?;
        for img in ["app-text.png", "app-helpers.png", "app-run.png"] {
            let (width, height) = png_dimensions(&site.docs.join("assets").join(img))?;
            assert!(html.contains(&format!(
                "<img src=\"../../assets/{img}\" width=\"{width}\" height=\"{height}\" loading=\"lazy\""
            )));
        }
        Ok(())
    }

    #[test]
    fn folded_examples_expose_a_control_and_keep_the_full_copy_text() {
        let html = code(
            &Example {
                language: "sh".into(),
                content: "echo first\n~ echo details\necho last".into(),
                line: 1,
            },
            3,
        );
        assert!(
            html.contains("aria-expanded=\"false\" aria-controls=\"code-3\" hidden>1 folded line")
        );
        assert!(html.contains("<pre id=\"code-3\"><code>echo first\n<span class=\"fold-line\">echo details\n</span>echo last"));
        assert!(html.contains("data-copy=\"echo first\necho details\necho last\""));
    }
}
