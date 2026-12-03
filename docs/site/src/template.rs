use crate::{Page, REPO, Site, markup::escape, nav::NAV};
use regex::Regex;
use std::{fmt::Write, sync::LazyLock};

static STRIP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<svg.*?</svg>|<[^>]+>").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]+").unwrap());
static FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{([a-z_]+)\}\}").unwrap());

fn navigation(site: &Site, current: &Page, up: &str) -> String {
    let mut output = String::from(
        "<label class=\"filter\"><span class=\"k\">/</span><input id=\"filter\" type=\"search\" placeholder=\"filter pages\" autocomplete=\"off\"></label>",
    );
    for &(title, sources) in NAV {
        write!(
            output,
            "\n<div class=\"group\"><div class=\"gtitle\">{}</div><ul>",
            escape(title)
        )
        .unwrap();
        for source in sources {
            let page = site.by_source(source.as_ref()).expect("navigation page");
            let (class, mark) = if page.source == current.source {
                (" class=\"here\" aria-current=\"page\"", "▶")
            } else {
                ("", " ")
            };
            write!(
                output,
                "<li><a href=\"{up}{}\"{class}><span class=\"mark\">{mark}</span>{}</a></li>",
                page.href(),
                escape(page.title())
            )
            .unwrap();
        }
        output.push_str("</ul></div>");
    }
    output
}

fn toc(page: &Page) -> String {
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
    if list.is_empty() {
        "<p class=\"muted\">no sections</p>".into()
    } else {
        format!("<ul>{list}</ul>")
    }
}

fn button(page: Option<&Page>, up: &str, rel: &str, arrow: &str) -> String {
    let Some(page) = page else {
        return "<span class=\"btn blank\"></span>".into();
    };
    let primary = if rel == "next" { " primary" } else { "" };
    format!(
        "<a class=\"btn{primary}\" rel=\"{rel}\" href=\"{up}{}\"><span class=\"muted\">{arrow}</span> {}</a>",
        page.href(),
        escape(page.title())
    )
}

fn commas(number: usize) -> String {
    let digits = number.to_string();
    digits
        .as_bytes()
        .rchunks(3)
        .rev()
        .map(|chunk| std::str::from_utf8(chunk).unwrap())
        .collect::<Vec<_>>()
        .join(",")
}

pub fn page(site: &Site, index: usize, body: &str) -> String {
    let page = &site.pages[index];
    let prev = index.checked_sub(1).and_then(|i| site.pages.get(i));
    let next = site.pages.get(index + 1);
    let up = page.up();
    let count = site.pages.len();
    let progress = (index + 1) as f64 / count as f64;
    let words = WORD.find_iter(&STRIP.replace_all(body, " ")).count();
    let title = if page.source == "index.md" {
        "deslopify-me".into()
    } else {
        format!("{} · deslopify-me", escape(page.title()))
    };
    let links = [("prev", prev), ("next", next)]
        .into_iter()
        .filter_map(|(rel, page)| {
            page.map(|page| format!("<link rel=\"{rel}\" href=\"{up}{}\">", page.href()))
        })
        .collect::<String>();
    let in_section = site
        .pages
        .iter()
        .filter(|other| other.section == page.section)
        .count();
    let here = site.pages[..=index]
        .iter()
        .filter(|other| other.section == page.section)
        .count();
    let next_tag = next.map_or_else(|| "<span class=\"pale\">the last page</span>".into(), |page| {
        format!("<span class=\"newbest\">★ NEXT</span><a class=\"nexttitle\" href=\"{up}{}\">{}</a><span class=\"pale\">[{}]</span><span class=\"key\">→</span>", page.href(), escape(page.title()), escape(&page.section.to_lowercase()))
    });
    let spark = (1..=4)
        .map(|steps| {
            let blocks = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
            blocks[(8 * (index + 1) * steps / (count * 4)).min(7)]
        })
        .collect::<String>();
    let meta = &site.battery["meta"];
    let fields = [
        ("title", title),
        ("page_title", escape(page.title())),
        ("up", up.clone()),
        ("links", links),
        ("section_lower", escape(&page.section.to_lowercase())),
        ("section", escape(page.section)),
        ("index", (index + 1).to_string()),
        ("pages_count", count.to_string()),
        (
            "minutes",
            ((words as f64 / 220.0).round_ties_even() as usize)
                .max(1)
                .to_string(),
        ),
        ("bar", format!("{progress:.3}")),
        ("percent", format!("{:.0}%", progress * 100.0)),
        ("position", format!("{here} of {in_section}")),
        ("spark", spark),
        ("next_tag", next_tag),
        (
            "parameters",
            site.battery["parameters"]
                .as_array()
                .expect("compiled parameters")
                .len()
                .to_string(),
        ),
        (
            "rubric",
            escape(
                meta["rubric_version"]
                    .as_str()
                    .expect("compiled rubric version"),
            ),
        ),
        (
            "judge",
            escape(meta["judge_model"].as_str().expect("compiled judge")),
        ),
        ("words", commas(words)),
        ("navigation", navigation(site, page, &up)),
        ("body", body.to_owned()),
        ("prev", button(prev, &up, "prev", "←")),
        ("next", button(next, &up, "next", "→")),
        ("repository", REPO.into()),
        ("edit", format!("{REPO}/edit/main/docs/{}", page.source)),
        ("toc", toc(page)),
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
