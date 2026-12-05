use crate::{Page, REPO, SITE_PATH, Site, markup::escape};
use regex::Regex;
use std::{fmt::Write, sync::LazyLock};

static FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{([a-z_]+)\}\}").unwrap());

fn navigation(site: &Site, current: Option<&Page>, up: &str) -> String {
    let mut output = String::from(
        "<div class=\"filter\" hidden><label for=\"filter\">Filter pages</label><input id=\"filter\" type=\"search\" placeholder=\"Page title\" autocomplete=\"off\"><p class=\"filter-results\" role=\"status\"></p></div>",
    );
    for pages in site.pages.chunk_by(|a, b| a.section == b.section) {
        write!(
            output,
            "\n<div class=\"group\"><p class=\"gtitle\">{}</p><ul>",
            escape(pages[0].section)
        )
        .unwrap();
        for page in pages {
            let state = if current.is_some_and(|current| current.source == page.source) {
                " aria-current=\"page\""
            } else {
                ""
            };
            write!(
                output,
                "<li><a href=\"{up}{}\"{state}>{}</a></li>",
                page.href(),
                escape(page.title())
            )
            .unwrap();
        }
        output.push_str("</ul></div>");
    }
    output
}

fn toc_links(page: &Page) -> String {
    let mut list = String::new();
    for heading in &page.markdown.headings {
        if matches!(heading.level, 2 | 3) {
            write!(
                list,
                "<li class=\"l{}\"><a href=\"#{}\">{}</a></li>",
                heading.level,
                escape(&heading.id),
                escape(&heading.title)
            )
            .unwrap();
        }
    }
    list
}

fn toc(page: &Page) -> String {
    let list = toc_links(page);
    if list.is_empty() {
        String::new()
    } else {
        format!(
            "<nav class=\"toc\" aria-labelledby=\"toc-title\"><p class=\"toc-title\" id=\"toc-title\">On this page</p><ul>{list}</ul></nav>"
        )
    }
}

pub fn compact_toc(page: &Page) -> String {
    if page
        .markdown
        .headings
        .iter()
        .filter(|heading| matches!(heading.level, 2 | 3))
        .count()
        < 4
    {
        return String::new();
    }
    let list = toc_links(page);
    format!(
        "<details class=\"toc-compact\"><summary>On this page</summary><nav aria-label=\"On this page\"><ul>{list}</ul></nav></details>\n"
    )
}

fn pager_link(page: Option<&Page>, up: &str, rel: &str, direction: &str) -> String {
    let Some(page) = page else {
        return String::new();
    };
    let primary = if rel == "next" { " primary" } else { "" };
    format!(
        "<a class=\"btn{primary}\" rel=\"{rel}\" href=\"{up}{}\"><span class=\"pager-label\">{direction}</span><strong>{}</strong></a>",
        page.href(),
        escape(page.title())
    )
}

fn moved_sections(site: &Site, url: &str, up: &str) -> String {
    let mut links = String::new();
    for (old, new) in &site.redirects {
        let Some((source, fragment)) = old.split_once('#') else {
            continue;
        };
        let target = new.split_once('#').map_or(new.as_str(), |(path, _)| path);
        if source == url && target != url {
            write!(
                links,
                "<a data-fragment=\"{}\" href=\"{up}{}\"></a>",
                escape(fragment),
                escape(new)
            )
            .unwrap();
        }
    }
    if links.is_empty() {
        links
    } else {
        format!("<template id=\"moved-sections\">{links}</template>")
    }
}

pub fn redirect(site: &Site, old: &str, new: &str) -> String {
    let up = "../".repeat(old.matches('/').count());
    let target = format!("{up}{}", escape(new));
    let moved = moved_sections(site, old, &up);
    format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Page moved</title><link rel=\"canonical\" href=\"{target}\"><meta http-equiv=\"refresh\" content=\"0; url={target}\"><script src=\"{up}assets/site.js\" defer></script><main><h1>Page moved</h1><a href=\"{target}\">Go to the new page</a></main>{moved}</html>\n"
    )
}

pub fn page(site: &Site, index: Option<usize>, body: &str) -> String {
    let current = index.map(|index| &site.pages[index]);
    let prev = index
        .and_then(|index| index.checked_sub(1))
        .and_then(|i| site.pages.get(i));
    let next = index.and_then(|index| site.pages.get(index + 1));
    let up = current.map_or_else(|| SITE_PATH.to_owned(), Page::up);
    let page_title = current.map_or("Page not found", Page::title);
    let title = if current.is_some_and(|page| page.source == "index.md") {
        "deslopify-me".into()
    } else {
        format!("{} · deslopify-me", escape(page_title))
    };
    let links = [("prev", prev), ("next", next)]
        .into_iter()
        .filter_map(|(rel, page)| {
            page.map(|page| format!("<link rel=\"{rel}\" href=\"{up}{}\">", page.href()))
        })
        .collect::<String>();
    let pager = if prev.is_some() || next.is_some() {
        format!(
            "<nav class=\"pager\" aria-label=\"Previous and next pages\">{}{}</nav>",
            pager_link(prev, &up, "prev", "Previous"),
            pager_link(next, &up, "next", "Next")
        )
    } else {
        String::new()
    };
    let fields = [
        ("title", title),
        ("page_title", escape(page_title)),
        ("up", up.clone()),
        ("links", links),
        ("navigation", navigation(site, current, &up)),
        ("body", body.to_owned()),
        ("pager", pager),
        ("repository", REPO.into()),
        (
            "edit",
            current.map_or_else(String::new, |page| {
                format!(
                    "<a href=\"{REPO}/edit/main/docs/{}\">Edit this page</a>",
                    page.source
                )
            }),
        ),
        ("toc", current.map_or_else(String::new, toc)),
        (
            "moved",
            current.map_or_else(String::new, |page| moved_sections(site, &page.url, &up)),
        ),
    ];
    FIELD
        .replace_all(include_str!("page.html"), |m: &regex::Captures<'_>| {
            fields
                .iter()
                .find(|(key, _)| *key == &m[1])
                .expect("template field")
                .1
                .clone()
        })
        .into_owned()
}
