"""Build and check the documentation site (GitHub Pages), styled like the deslopify-me TUI.

    uv run python docs/build.py build [--out _site]   # write the static site
    uv run python docs/build.py check                 # every docs check; exits 1 on a violation
    uv run python docs/build.py urls --write          # regenerate docs/urls.txt after adding or renaming a page or heading

The source is the Markdown under docs/ named in NAV. Links between pages are relative .md links, so the files also read on GitHub.
The checks: every code block is checked against the code (examples), every public surface has a Reference entry and every entry names
one (coverage), Learn, Guides and quick starts link every mention of an entry (cross-links), every internal link and anchor resolves
(links), and a URL that leaves docs/urls.txt has a redirect (redirects).
"""

from __future__ import annotations

import argparse
import ast
import contextlib
import html
import io
import json
import re
import runpy
import shlex
import shutil
import sys
from dataclasses import dataclass, field
from pathlib import Path

from markdown_it import MarkdownIt
from mdit_py_plugins.container import container_plugin
from pygments import highlight
from pygments.formatters import HtmlFormatter
from pygments.lexers import get_lexer_by_name
from pygments.style import Style
from pygments.token import (
    Comment,
    Error,
    Generic,
    Keyword,
    Name,
    Number,
    Operator,
    Punctuation,
    String,
    Text,
    Token,
)

DOCS = Path(__file__).resolve().parent
ROOT = DOCS.parent
REPO = "https://github.com/nicolas-found42/deslopify-me"
SITE = "https://nicolas-found42.github.io/deslopify-me/"

# The navigation, in reading order. Each section is (title, [source pages]).
NAV: list[tuple[str, list[str]]] = [
    ("Start", ["index.md"]),
    ("Quick starts", ["quick-start/app.md", "quick-start/cli.md"]),
    (
        "Learn",
        [
            "learn/why.md",
            "learn/writers-and-judge.md",
            "learn/parameters.md",
            "learn/units.md",
            "learn/tries.md",
            "learn/search.md",
            "learn/acceptance.md",
            "learn/profiles.md",
            "learn/writer-team.md",
            "learn/limits.md",
            "learn/run-records.md",
            "learn/calibration.md",
        ],
    ),
    (
        "Guides",
        [
            "guides/academic-paper.md",
            "guides/writers-from-several-providers.md",
            "guides/check-an-edit-offline.md",
            "guides/why-a-run-did-not-pass.md",
            "guides/watch-runs-live.md",
            "guides/keep-a-flagged-word.md",
            "guides/limit-spending.md",
            "guides/deslop-the-clipboard.md",
            "guides/run-the-benchmark.md",
            "guides/calibrate-the-floors.md",
        ],
    ),
    (
        "Reference",
        [
            "reference/cli.md",
            "reference/keys.md",
            "reference/parameters.md",
            "reference/outcomes.md",
            "reference/run-folder.md",
            "reference/events.md",
            "reference/providers.md",
            "reference/environment.md",
            "reference/tools.md",
            "reference/glossary.md",
        ],
    ),
]
CROSSLINKED = (
    "quick-start/",
    "learn/",
    "guides/",
)  # pages whose entry mentions must link to the entry
SHELL_OK = {
    "cargo",
    "uv",
    "git",
    "cd",
    "export",
    "gh",
    "pbpaste",
    "pbcopy",
    "open",
    "cat",
    "ls",
    "mkdir",
    "./watch.command",
    "python3",
    "brew",
    "curl",
    "echo",
    "read",
}


# --------------------------------------------------------------------------- pages
@dataclass
class Heading:
    level: int
    id: str
    text: str
    names: list[str] = field(
        default_factory=list
    )  # the code spans of an entry heading (a heading that is only code spans)


@dataclass
class Code:
    lang: str
    body: str
    line: int


@dataclass
class Mention:
    name: str
    href: str | None  # the link around the code span, if any
    line: int


@dataclass
class Page:
    src: str  # docs-relative path of the Markdown, e.g. learn/why.md
    section: str
    title: str = ""
    body: str = ""
    headings: list[Heading] = field(default_factory=list)
    links: list[tuple[str, int]] = field(
        default_factory=list
    )  # raw hrefs as written, with their line
    code: list[Code] = field(default_factory=list)
    mentions: list[Mention] = field(default_factory=list)
    aliases: list[tuple[str, str]] = field(
        default_factory=list
    )  # (old anchor, heading id) from redirects

    @property
    def url(self) -> str:
        """Site path of the page, a directory: learn/why.md -> learn/why/; index.md -> ''."""
        stem = self.src[:-3]
        return "" if stem == "index" else stem.removesuffix("/index") + "/"


def all_pages() -> list[Page]:
    return [Page(src, title) for title, srcs in NAV for src in srcs]


def slug(text: str) -> str:
    s = re.sub(r"[^\w\s+.-]", "", text.lower()).strip()
    return re.sub(r"\s+", "-", s)


# --------------------------------------------------------------------------- rendering
class TuiStyle(Style):
    """Pygments colours taken from the TUI palette (tui.py and Textual's dark theme)."""

    background_color = "#191919"
    styles = {
        Token: "#e0e0e0",
        Text: "#e0e0e0",
        Error: "#ff6b6b",
        Comment: "italic #808080",
        Keyword: "bold #e551ba",
        Keyword.Constant: "#ffaf5f",
        Operator: "#9e9e9e",
        Punctuation: "#9e9e9e",
        Name.Builtin: "#5fd7ff",
        Name.Function: "#5fd7ff",
        Name.Class: "bold #5fd7ff",
        Name.Decorator: "#ffd75f",
        Name.Attribute: "#87d787",
        Name.Tag: "#e551ba",
        Name.Variable: "#ffd75f",
        String: "#afffaf",
        String.Escape: "#ffaf5f",
        Number: "#ffaf5f",
        Generic.Prompt: "#ffa62b",
        Generic.Output: "#9e9e9e",
        Generic.Heading: "bold #fea62b",
        Generic.Deleted: "#c27878",
        Generic.Inserted: "#afffaf",
    }


LANG_ALIASES = {
    "sh": "bash",
    "shell": "bash",
    "jsonl": "json",
    "text": "text",
    "console": "text",
    "output": "text",
}
NOT_CODE = {
    "text",
    "console",
    "output",
}  # explicitly marked as not code: the examples check skips them


def code_html(body: str, lang: str) -> str:
    lexer = get_lexer_by_name(LANG_ALIASES.get(lang, lang) or "text")
    lines = body.split("\n")
    shown, folded = [], 0
    out = []
    for (
        line
    ) in lines:  # lines prefixed '~ ' are folded: hidden until the reader expands them
        if line.startswith("~ ") or line == "~":
            folded += 1
            out.append(("fold", line[2:]))
        else:
            out.append(("show", line))
    rendered = (
        highlight(
            "\n".join(t for _, t in out),
            lexer,
            HtmlFormatter(nowrap=True, style=TuiStyle),
        )
        .rstrip("\n")
        .split("\n")
    )
    rows = []
    for (kind, _), row in zip(out, rendered):
        rows.append(f'<span class="fold-line">{row}</span>' if kind == "fold" else row)
    shown = "\n".join(rows)
    toggle = (
        f'<button class="fold-toggle" type="button">▶ {folded} folded line{"s" * (folded != 1)}</button>'
        if folded
        else ""
    )
    copy = "\n".join(t for _, t in out).strip("\n")
    return (
        f'<div class="panel code{" has-fold" if folded else ""}"><span class="ptitle"><b>{html.escape(lang or "code")}</b></span>'
        f'<button class="copy" type="button" data-copy="{html.escape(copy, quote=True)}">copy</button>{toggle}<pre><code>{shown}</code></pre></div>'
    )


def make_md() -> MarkdownIt:
    md = MarkdownIt(
        "commonmark", {"html": True, "linkify": False, "typographer": False}
    ).enable(["table", "strikethrough"])

    def aside_open(self, tokens, idx, options, env):
        info = tokens[idx].info.strip().removeprefix("aside").strip()
        if tokens[idx].nesting == 1:
            return f'<details class="aside"><summary>{html.escape(info or "More")}</summary>\n'
        return "</details>\n"

    def note_open(self, tokens, idx, options, env):
        if tokens[idx].nesting == 1:
            return '<div class="note">'
        return "</div>\n"

    md.use(container_plugin, name="aside", render=aside_open)
    md.use(container_plugin, name="note", render=note_open)
    return md


class Renderer:
    def __init__(self, pages: list[Page]):
        self.pages = pages
        self.by_src = {p.src: p for p in pages}
        self.md = make_md()

    def parse(self, page: Page) -> None:
        text = (DOCS / page.src).read_text()
        page.body = text
        tokens = self.md.parse(text)
        used: set[str] = set()
        link_stack: list[str | None] = []
        for i, tok in enumerate(tokens):
            line = (tok.map[0] + 1) if tok.map else 0
            if tok.type == "heading_open":
                inline = tokens[i + 1]
                raw = inline.content
                m = re.search(r"\s*\{#([^}\s]+)\}\s*$", raw)
                explicit = m.group(1) if m else None
                if m:
                    raw = raw[: m.start()]
                    inline.content = raw
                    inline.children = self.md.parseInline(raw)[0].children
                kids = [
                    c
                    for c in inline.children or []
                    if not (c.type == "text" and not c.content.strip(" ,/"))
                ]
                names = (
                    [c.content for c in kids]
                    if kids and all(c.type == "code_inline" for c in kids)
                    else []
                )
                hid = explicit or (
                    re.sub(r"\s+", "-", names[0])
                    if len(names) == 1
                    else slug(re.sub(r"`", "", raw))
                )
                base, n = hid, 2
                while hid in used:
                    hid, n = f"{base}-{n}", n + 1
                used.add(hid)
                tok.attrSet("id", hid)
                level = int(tok.tag[1])
                plain = re.sub(r"`", "", raw).strip()
                if level == 1 and not page.title:
                    page.title = plain
                page.headings.append(Heading(level, hid, plain, names))
            elif tok.type == "fence":
                page.code.append(
                    Code(
                        tok.info.strip().split()[0] if tok.info.strip() else "",
                        tok.content,
                        line,
                    )
                )
            elif tok.type == "inline":
                in_heading = i > 0 and tokens[i - 1].type == "heading_open"
                for child in tok.children or []:
                    if child.type == "link_open":
                        href = child.attrGet("href") or ""
                        link_stack.append(href)
                        page.links.append((href, line))
                    elif child.type == "link_close":
                        link_stack.pop() if link_stack else None
                    elif child.type == "image":
                        page.links.append((child.attrGet("src") or "", line))
                    elif child.type == "code_inline" and not in_heading:
                        page.mentions.append(
                            Mention(
                                child.content,
                                link_stack[-1] if link_stack else None,
                                line,
                            )
                        )
            elif tok.type == "html_block" or tok.type == "html_inline":
                for href in re.findall(r'href="([^"]+)"', tok.content):
                    page.links.append((href, line))
        page._tokens = tokens  # type: ignore[attr-defined]

    def resolve(self, page: Page, href: str) -> str:
        """A source href (relative .md link, repo file, or URL) as a site-relative href from `page`."""
        if re.match(r"^[a-z]+:", href) or href.startswith("#"):
            return href
        path, _, frag = href.partition("#")
        target = (DOCS / page.src).parent.joinpath(path).resolve()
        rel = (
            target.relative_to(DOCS).as_posix() if target.is_relative_to(DOCS) else None
        )
        if rel in self.by_src:
            url = self.by_src[rel].url
            depth = page.url.count("/")
            out = "../" * depth + url
            return (out or "./") + (f"#{frag}" if frag else "")
        if target.is_relative_to(ROOT):  # a repository file: link to it on GitHub
            kind = "tree" if target.is_dir() else "blob"
            return f"{REPO}/{kind}/main/{target.relative_to(ROOT).as_posix()}" + (
                f"#{frag}" if frag else ""
            )
        return href

    def render(self, page: Page) -> str:
        tokens = page._tokens  # type: ignore[attr-defined]
        for tok in tokens:
            if tok.type == "inline":
                for child in tok.children or []:
                    if child.type == "link_open":
                        href = child.attrGet("href") or ""
                        new = self.resolve(page, href)
                        child.attrSet("href", new)
                        if new.startswith("http") and not new.startswith(SITE):
                            child.attrSet("class", "ext")
            elif tok.type in ("html_block",):
                tok.content = re.sub(
                    r'(href|src)="([^"]+)"',
                    lambda m: f'{m.group(1)}="{self.resolve(page, m.group(2))}"',
                    tok.content,
                )
        self.md.options["highlight"] = None
        rules = self.md.renderer.rules

        def fence(tokens, idx, options, env):
            tok = tokens[idx]
            lang = tok.info.strip().split()[0] if tok.info.strip() else ""
            return code_html(tok.content.rstrip("\n"), lang)

        def heading_open(tokens, idx, options, env):
            tok = tokens[idx]
            hid = tok.attrGet("id")
            alias = "".join(
                f'<span class="alias" id="{html.escape(a)}"></span>'
                for a, h in page.aliases
                if h == hid
            )
            return f'{alias}<{tok.tag} id="{html.escape(hid)}">'

        def heading_close(tokens, idx, options, env):
            tok = tokens[idx]
            hid = tokens[idx - 2].attrGet("id")
            return f' <a class="anchor" href="#{html.escape(hid)}" aria-label="link to this heading">#</a></{tok.tag}>\n'

        def table_open(tokens, idx, options, env):
            return '<div class="table"><table>\n'

        def table_close(tokens, idx, options, env):
            return "</table></div>\n"

        rules["fence"] = fence
        rules["heading_open"] = heading_open
        rules["heading_close"] = heading_close
        rules["table_open"] = table_open
        rules["table_close"] = table_close
        out = self.md.renderer.render(tokens, self.md.options, {})
        return re.sub(
            r'<p><img src="([^"]+\.svg)" alt="([^"]*)"\s*/?></p>',
            lambda m: self.figure(page, m.group(1), m.group(2)),
            out,
        )

    def figure(self, page: Page, src: str, alt: str) -> str:
        """A local SVG screenshot, inlined so it draws with the page's Fira Code, captioned with its alt text."""
        svg = (DOCS / page.src).parent.joinpath(src).resolve().read_text()
        svg = re.sub(r"^<\?xml[^>]*>\s*", "", svg)
        svg = svg.replace("<svg ", f'<svg role="img" aria-label="{alt}" ', 1)
        return f'<figure class="shot">{svg}<figcaption>{alt}</figcaption></figure>\n'


# --------------------------------------------------------------------------- the page template
def nav_html(pages: list[Page], current: Page) -> str:
    depth = current.url.count("/")
    up = "../" * depth
    out = [
        '<label class="filter"><span class="k">/</span><input id="filter" type="search" placeholder="filter pages" autocomplete="off"></label>'
    ]
    for title, srcs in NAV:
        items = []
        for src in srcs:
            p = next(x for x in pages if x.src == src)
            cls = ' class="here" aria-current="page"' if p is current else ""
            mark = "▶" if p is current else " "
            items.append(
                f'<li><a href="{up}{p.url or "./"}"{cls}><span class="mark">{mark}</span>{html.escape(p.title)}</a></li>'
            )
        out.append(
            f'<div class="group"><div class="gtitle">{html.escape(title)}</div><ul>{"".join(items)}</ul></div>'
        )
    return "\n".join(out)


def toc_html(page: Page) -> str:
    items = [
        f'<li class="l{h.level}"><a href="#{html.escape(h.id)}">{html.escape(h.text)}</a></li>'
        for h in page.headings
        if h.level in (2, 3)
    ]
    return f"<ul>{''.join(items)}</ul>" if items else '<p class="muted">no sections</p>'


def position(page: Page, pages: list[Page]) -> str:
    """'5 of 12': where the page sits in its section, for the status panel."""
    same = [p for p in pages if p.section == page.section]
    return f"{same.index(page) + 1} of {len(same)}"


def spark(done: int, total: int) -> str:
    """Four block glyphs climbing with progress, like the dashboard's failing-parameters sparkline."""
    blocks = "▁▂▃▄▅▆▇█"
    return "".join(
        blocks[min(7, int(8 * done / total * (k + 1) / 4))] for k in range(4)
    )


def next_tag(nxt: Page | None, up: str) -> str:
    if nxt is None:
        return '<span class="pale">the last page</span>'
    return (
        f'<span class="newbest">★ NEXT</span><a class="nexttitle" href="{up}{nxt.url or "./"}">{html.escape(nxt.title)}</a>'
        f'<span class="pale">[{html.escape(nxt.section.lower())}]</span><span class="key">→</span>'
    )


def facts() -> dict:
    """The numbers the status panel shows, read from the battery so they cannot drift."""
    sys.path[:0] = [str(ROOT / "src")]
    from policy import battery

    return {
        "n": len(battery.BATTERY),
        "rubric": battery.RUBRIC_VERSION,
        "judge": battery.DEFAULT_JUDGE,
    }


def page_html(page: Page, pages: list[Page], body: str) -> str:
    depth = page.url.count("/")
    up = "../" * depth
    flat = [p for p in pages]
    i = flat.index(page)
    prev, nxt = (
        (flat[i - 1] if i > 0 else None),
        (flat[i + 1] if i + 1 < len(flat) else None),
    )

    def btn(p: Page | None, rel: str, label: str) -> str:
        if p is None:
            return '<span class="btn blank"></span>'
        primary = " primary" if rel == "next" else ""
        return f'<a class="btn{primary}" rel="{rel}" href="{up}{p.url or "./"}"><span class="muted">{label}</span> {html.escape(p.title)}</a>'

    links = "".join(
        f'<link rel="{rel}" href="{up}{p.url or "./"}">'
        for rel, p in (("prev", prev), ("next", nxt))
        if p
    )
    words = len(
        re.findall(r"\w+", re.sub(r"<svg.*?</svg>|<[^>]+>", " ", body, flags=re.S))
    )
    f = facts()
    edit = f"{REPO}/edit/main/docs/{page.src}"
    title = "deslopify-me" if page.src == "index.md" else f"{page.title} · deslopify-me"
    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(title)}</title>
<meta name="description" content="deslopify-me documentation: {html.escape(page.title)}">
<link rel="preconnect" href="https://fonts.googleapis.com"><link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Fira+Code:wght@400;700&display=swap">
<link rel="stylesheet" href="{up}assets/site.css">
<link rel="icon" href="{up}assets/favicon.svg" type="image/svg+xml">
{links}
</head>
<body>
<header class="hdr"><span class="icon">⭘</span><span class="htitle">deslopify-me <span class="sub">— {html.escape(page.section.lower())} · {html.escape(page.title)}</span></span><button class="menu" type="button" aria-label="pages">≡ pages</button></header>
<section class="top panel heavy green" aria-label="where you are">
<div class="row"><span class="tag">◆ DESLOPIFY</span><span class="state">DOCS</span><b>page {i + 1}/{len(flat)}</b><span class="dim">⏱ {max(1, round(words / 220))} min</span><span class="bar" style="--p:{(i + 1) / len(flat):.3f}"></span></div>
<div class="row second"><b>{html.escape(page.section)}</b><span class="muted">({position(page, pages)})</span><span class="sep">·</span><span class="muted">{f["n"]} parameters · rubric {f["rubric"]} · judged by {f["judge"]}</span></div>
<div class="row second"><span class="muted">read</span><span class="spark">{spark(i + 1, len(flat))}</span><b>{i + 1}→{len(flat)}</b><span class="sep">·</span><span class="pale">{(i + 1) / len(flat):.0%} of the docs read</span><span class="sep">·</span>{next_tag(nxt, up)}</div>
</section>
<div class="screen">
<nav class="panel nav pink" aria-label="pages"><span class="ptitle"><b>docs</b> <span class="muted">{len(pages)} pages</span></span><div class="scroll">
{nav_html(pages, page)}
</div></nav>
<main class="panel page green"><span class="ptitle"><b>{html.escape(page.title)}</b> <span class="muted">{html.escape(page.section.lower())} · {words:,} words</span></span><div class="scroll" id="main" tabindex="-1">
<article>
{body}
</article>
<div class="pager">{btn(prev, "prev", "←")}{btn(nxt, "next", "→")}</div>
<p class="edit muted"><a href="{edit}" class="ext">edit this page</a> · <a href="{REPO}" class="ext">repository</a></p>
</div></main>
<aside class="panel toc grey" aria-label="on this page"><span class="ptitle"><b>on this page</b></span><div class="scroll">
{toc_html(page)}
</div></aside>
</div>
<footer class="ftr"><span><kbd>←</kbd>Previous page</span><span><kbd>→</kbd>Next page</span><span><kbd>j</kbd>Scroll down</span><span><kbd>k</kbd>Scroll up</span><span><kbd>/</kbd>Filter pages</span><span><kbd>g</kbd>Top</span></footer>
<script src="{up}assets/site.js"></script>
</body>
</html>
"""


def load(pages: list[Page] | None = None) -> tuple[Renderer, list[Page]]:
    pages = pages or all_pages()
    r = Renderer(pages)
    for p in pages:
        r.parse(p)
    for old, new in redirects():
        if (
            "#" in old and "#" in new
        ):  # an anchor that moved: an alias on its new heading
            page_src, anchor = new.split("#", 1)
            target = next((p for p in pages if p.url == page_src), None)
            if target:
                target.aliases.append((old.split("#", 1)[1], anchor))
    return r, pages


def build(out: Path) -> None:
    r, pages = load()
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    shutil.copytree(DOCS / "assets", out / "assets")
    for p in pages:
        body = r.render(p)
        dest = out / p.url / "index.html"
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(page_html(p, pages, body))
    for (
        old,
        new,
    ) in redirects():  # a page that moved: a stub that forwards to its new home
        if "#" in old:
            continue
        dest = out / old / "index.html"
        dest.parent.mkdir(parents=True, exist_ok=True)
        target = "../" * old.count("/") + new
        dest.write_text(
            f'<!doctype html><meta charset="utf-8"><title>Moved</title><link rel="canonical" href="{target}">'
            f'<meta http-equiv="refresh" content="0; url={target}"><a href="{target}">moved here</a>\n'
        )
    (out / ".nojekyll").write_text("")
    # GitHub Pages serves 404.html at whatever path was missing, so its relative links resolve from the site root
    root = "/" + SITE.split("/", 3)[3]
    (out / "404.html").write_text(
        (out / "index.html")
        .read_text()
        .replace(
            "<title>deslopify-me</title>",
            f'<title>Not found · deslopify-me</title><base href="{root}">',
        )
    )
    print(f"built {len(pages)} pages into {out}")


# --------------------------------------------------------------------------- URL list and redirects
def redirects() -> list[tuple[str, str]]:
    f = DOCS / "redirects.txt"
    rows = []
    for line in f.read_text().splitlines() if f.exists() else []:
        line = line.split("  #", 1)[0].strip()
        if line and not line.startswith("#"):
            old, new = line.split()
            rows.append((old, new))
    return rows


def url_list(pages: list[Page]) -> list[str]:
    urls = []
    for p in pages:
        urls.append(p.url or "/")
        urls += [f"{p.url}#{h.id}" for h in p.headings if h.level > 1]
    return urls


# --------------------------------------------------------------------------- checks
class Problems(list):
    def add(self, check: str, where: str, msg: str) -> None:
        self.append(f"[{check}] {where}: {msg}")


def script_parsers() -> dict[str, Path]:
    """Map installed, checkout, and maintenance command names to their real parsers."""
    commands = runpy.run_path(str(ROOT / "tools/install.py"))["COMMANDS"]
    scripts = {name: ROOT / "src" / script for name, script in commands.items()}
    scripts.update({script: ROOT / "src" / script for script in commands.values()})
    for name in (
        "docs/build.py",
        "tools/install.py",
        "tools/live/live_academic.py",
        "tests/live_academic.py",
    ):
        scripts[name] = ROOT / name
    return scripts


class _Parsed(Exception):
    pass


def parse_command(script: Path, args: list[str]) -> str | None:
    """Parse `args` with the script's own argparse parser, without running the script. Returns an error, or None when they parse."""
    real_parse = argparse.ArgumentParser.parse_args

    def fake_parse(self, a=None, namespace=None):
        try:
            real_parse(self, args, namespace)
        except SystemExit as exit:
            if exit.code != 0:
                raise
        raise _Parsed

    err = io.StringIO()
    old_argv, old_path = sys.argv[:], sys.path[:]
    sys.path[:0] = [str(ROOT / "src"), str(script.parent)]
    argparse.ArgumentParser.parse_args = fake_parse  # type: ignore[method-assign]
    sys.argv = [str(script), *args]
    try:
        with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
            runpy.run_path(str(script), run_name="__main__")
    except _Parsed:
        return None
    except SystemExit as e:
        return (
            err.getvalue().strip().splitlines()[-1]
            if err.getvalue().strip()
            else f"exited {e.code}"
        )
    except Exception as e:  # noqa: BLE001 - a script that cannot even reach its parser is a docs failure too
        return f"{type(e).__name__}: {e}"
    finally:
        argparse.ArgumentParser.parse_args = real_parse  # type: ignore[method-assign]
        sys.argv, sys.path[:] = old_argv, old_path
    return "the script finished without parsing any arguments"


def shell_commands(body: str) -> list[str]:
    joined = re.sub(r"\\\n\s*", " ", body)
    cmds = []
    for line in joined.splitlines():
        line = (
            line.split(" #", 1)[0].strip() if not line.lstrip().startswith("#") else ""
        )
        if line:
            cmds += [
                c.strip() for c in re.split(r"\s(?:&&|\|\||;)\s", line) if c.strip()
            ]
    return cmds


def check_examples(pages: list[Page], probs: Problems) -> None:
    scripts = script_parsers()
    for p in pages:
        for c in p.code:
            where = f"{p.src}:{c.line}"
            body = "\n".join(
                line[2:] if line.startswith("~ ") else line
                for line in c.body.split("\n")
            )
            if not c.lang:
                probs.add(
                    "examples",
                    where,
                    "code block without a language; mark output as `text`",
                )
            elif c.lang in NOT_CODE:
                continue
            elif c.lang == "python":
                try:
                    compile(body, where, "exec")
                except SyntaxError as e:
                    probs.add("examples", where, f"python does not compile: {e}")
            elif c.lang in ("json", "jsonl"):
                docs = (
                    [body]
                    if c.lang == "json"
                    else [line for line in body.splitlines() if line.strip()]
                )
                for d in docs:
                    try:
                        json.loads(d)
                    except ValueError as e:
                        probs.add("examples", where, f"invalid {c.lang}: {e}")
            elif c.lang in ("sh", "bash"):
                for cmd in shell_commands(body):
                    for part in cmd.split(" | "):
                        part = re.sub(
                            r"\s+\d?>>?\s*\S+", "", part
                        )  # output redirections are the shell's, not the command's
                        try:
                            words = shlex.split(part)
                        except ValueError as e:
                            probs.add("examples", where, f"cannot split `{part}`: {e}")
                            continue
                        if words[:2] == ["uv", "run"]:
                            rest, skip = [], False
                            for w in words[
                                2:
                            ]:  # uv's own options: --locked, --quiet, --with PACKAGE
                                if skip:
                                    skip = False
                                elif w == "--with":
                                    skip = True
                                elif w not in ("--locked", "--quiet"):
                                    rest.append(w)
                            if rest[:1] == ["python"]:
                                rest = rest[1:]
                            script = rest[0] if rest else ""
                            if script not in scripts:
                                probs.add(
                                    "examples",
                                    where,
                                    f"`uv run {script}` is not a known entry point",
                                )
                                continue
                            error = parse_command(scripts[script], rest[1:])
                            if error:
                                probs.add(
                                    "examples",
                                    where,
                                    f"`{part}` does not parse: {error}",
                                )
                        elif words and words[0] in scripts:
                            error = parse_command(scripts[words[0]], words[1:])
                            if error:
                                probs.add(
                                    "examples",
                                    where,
                                    f"`{part}` does not parse: {error}",
                                )
                        elif (
                            words
                            and words[0] not in SHELL_OK
                            and not words[0].startswith("./")
                        ):
                            probs.add(
                                "examples",
                                where,
                                f"unknown command `{words[0]}`; add it to SHELL_OK if it is not a project entry point",
                            )
            else:
                probs.add("examples", where, f"no checker for `{c.lang}` blocks")


def entries(pages: list[Page]) -> dict[str, list[tuple[Page, Heading]]]:
    out: dict[str, list[tuple[Page, Heading]]] = {}
    for p in pages:
        if p.src.startswith("reference/"):
            for h in p.headings:
                for name in h.names:
                    out.setdefault(name, []).append((p, h))
    return out


def expected_surface() -> dict[str, set[str]]:
    """Every public surface of the tool, read from the code itself, keyed by the Reference page that must cover it."""
    sys.path[:0] = [str(ROOT / "src")]
    import deslop
    import providers
    import runner
    from policy import battery

    flags = set()
    for a in deslop.build_parser()._actions:
        if isinstance(a, argparse._HelpAction):
            continue
        flags.add(
            a.dest
            if not a.option_strings
            else max(a.option_strings, key=len)
            if a.dest != "max_iters"
            else "--max-rounds"
        )
    from ui.app import (  # noqa: F401
        DeslopApp,
        ModelPicker,
        PromptDialog,
        RunScreen,
        SetupScreen,
        TeamTable,
    )

    keys = set()
    for cls in (
        DeslopApp,
        SetupScreen,
        TeamTable,
        ModelPicker,
        PromptDialog,
        RunScreen,
    ):
        for b in cls.__dict__.get("BINDINGS", ()):
            key = b.key if hasattr(b, "key") else b[0]
            if key.isdigit():
                key = "0–9"
            keys |= set(key.split(","))
    from ui import watch

    app = watch.make_app(ROOT, every=60)
    keys |= {b[0] for b in app.BINDINGS}
    events = set()
    env = set()
    for f in (ROOT / "src").rglob("*.py"):
        source = f.read_text()
        for call in ast.walk(ast.parse(source)):
            if not (
                isinstance(call, ast.Call)
                and isinstance(call.func, ast.Attribute)
                and call.func.attr == "event"
                and call.args
            ):
                continue
            name = call.args[0]
            choices = (
                (name.body, name.orelse) if isinstance(name, ast.IfExp) else (name,)
            )
            events.update(
                value.value
                for value in choices
                if isinstance(value, ast.Constant) and isinstance(value.value, str)
            )
        env |= set(
            re.findall(
                r"""environ(?:\.get)?\(?\[?\s*["']([A-Z][A-Z0-9_]+)["']""",
                source,
            )
        )
        env |= set(re.findall(r"""getenv\(\s*["']([A-Z][A-Z0-9_]+)["']""", source))
    for prov in providers.PROVIDERS.values():
        env |= set(prov.env)
    outcomes = set(
        re.findall(
            r"""outcome_code\s*=\s*['"]([A-Z_]+)['"]""",
            (ROOT / "src/engine.py").read_text(),
        )
    )
    outcomes |= set(
        re.findall(
            r'"(PASS|FAIL|INCOMPLETE)"', (ROOT / "src/policy/evaluation.py").read_text()
        )
    )
    files = set(runner.RUN_RECORD_NAMES)
    for f in ("engine.py", "runner.py"):
        files |= set(
            re.findall(
                r"""out_dir\s*/\s*["']([\w.]+)["']""", (ROOT / "src" / f).read_text()
            )
        )
    files |= {"events.jsonl", "settings.json"}
    tools = set()
    probes = {
        "calibration.py": [[], ["prepare"], ["plan"]]
    }  # calibration.py hands prepare/freeze and plan/template/compare-framing to other parsers
    for script in (
        "observe.py",
        "bench.py",
        "calibration.py",
        "make_battery.py",
        "corpus_floors.py",
    ):
        for argv in probes.get(script, [[]]):
            tools |= {
                f"{script} {x}" for x in tool_surface(ROOT / "src" / script, argv)
            }
    return {
        "reference/cli.md": flags,
        "reference/keys.md": keys,
        "reference/parameters.md": set(battery.EXPECTED_IDS),
        "reference/events.md": events,
        "reference/providers.md": set(providers.PROVIDERS),
        "reference/environment.md": env,
        "reference/outcomes.md": outcomes,
        "reference/run-folder.md": files,
        "reference/tools.md": tools,
    }


def tool_surface(script: Path, argv: list[str]) -> set[str]:
    """The subcommands and long options of a script's parser, as 'sub --flag' strings (the script name is added by the caller)."""
    captured: list[argparse.ArgumentParser] = []
    real_parse = argparse.ArgumentParser.parse_args

    def grab(self, a=None, namespace=None):
        captured.append(self)
        raise _Parsed

    argparse.ArgumentParser.parse_args = grab  # type: ignore[method-assign]
    old_argv = sys.argv[:]
    sys.argv = [str(script), *argv]
    try:
        with (
            contextlib.redirect_stdout(io.StringIO()),
            contextlib.redirect_stderr(io.StringIO()),
        ):
            runpy.run_path(str(script), run_name="__main__")
    except (_Parsed, SystemExit):
        pass
    finally:
        argparse.ArgumentParser.parse_args = real_parse  # type: ignore[method-assign]
        sys.argv = old_argv
    out: set[str] = set()

    def walk(parser: argparse.ArgumentParser, prefix: str) -> None:
        for a in parser._actions:
            if isinstance(a, argparse._HelpAction):
                continue
            if isinstance(a, argparse._SubParsersAction):
                for name, sub in a.choices.items():
                    out.add((prefix + " " + name).strip())
                    walk(sub, (prefix + " " + name).strip())
            elif a.option_strings:
                out.add((prefix + " " + max(a.option_strings, key=len)).strip())
            else:
                out.add((prefix + " " + a.dest.upper()).strip())

    for parser in captured[:1]:
        walk(parser, "")
    return out


def check_coverage(pages: list[Page], probs: Problems) -> None:
    for src, names in expected_surface().items():
        page = next((p for p in pages if p.src == src), None)
        if page is None:
            probs.add("coverage", src, "missing Reference page")
            continue
        documented = {n for h in page.headings for n in h.names}
        for missing in sorted(names - documented):
            probs.add("coverage", src, f"`{missing}` has no entry")
        for stale in sorted(documented - names):
            probs.add(
                "coverage", src, f"entry `{stale}` names nothing the code exposes"
            )
    from policy import (
        battery,  # the question of each parameter is its signature: the entry quotes it exactly
    )

    params = next(p for p in pages if p.src == "reference/parameters.md")
    sections = re.split(r"^### ", params.body, flags=re.M)
    for prm in battery.BATTERY:
        sec = next((s for s in sections if s.startswith(f"`{prm.id}`")), "")
        if prm.q not in sec:
            probs.add(
                "coverage",
                "reference/parameters.md",
                f"`{prm.id}`: its entry must quote the current question: {prm.q!r}",
            )
        if sec and f"{prm.threshold:.2f}" not in sec:
            probs.add(
                "coverage",
                "reference/parameters.md",
                f"`{prm.id}`: its entry must state the current floor {prm.threshold:.2f}",
            )


def check_crosslinks(pages: list[Page], r: Renderer, probs: Problems) -> None:
    ents = entries(pages)
    unique = {
        name: where[0]
        for name, where in ents.items()
        if len(where) == 1 and len(name) >= 3
    }
    for p in pages:
        if p.src.startswith(CROSSLINKED):
            for m in p.mentions:
                key = (
                    m.name
                    if m.name in unique
                    else m.name.split()[0].split("=")[0]
                    if m.name.split() and m.name.split()[0].split("=")[0] in unique
                    else None
                )
                if key is None:
                    continue
                ep, eh = unique[key]
                want = f"{ep.src}#{eh.id}"
                got = target_of(p, m.href) if m.href else None
                if got != want:
                    probs.add(
                        "cross-links",
                        f"{p.src}:{m.line}",
                        f"`{m.name}` must link to its entry ({rel_md(p.src, ep.src)}#{eh.id})",
                    )
        if p.src.startswith("reference/") and p.src != "reference/glossary.md":
            sections = re.split(r"^(?=#{2,4} )", p.body, flags=re.M)
            for sec in sections:
                first = sec.splitlines()[0] if sec.strip() else ""
                if re.match(r"^#{2,4} `", first) and "../learn/" not in sec:
                    probs.add(
                        "cross-links",
                        p.src,
                        f"entry {first.strip('# ')} has no link to Learn",
                    )


def rel_md(frm: str, to: str) -> str:
    return (
        Path(Path(to).as_posix()).relative_to(Path(frm).parent).as_posix()
        if to.startswith(str(Path(frm).parent)) and Path(frm).parent.as_posix() != "."
        else "../" * frm.count("/") + to
    )


def target_of(page: Page, href: str) -> str | None:
    """`page`-relative href -> 'src#anchor' (or 'src' alone), for a docs page; None otherwise."""
    if re.match(r"^[a-z]+:", href):
        return None
    path, _, frag = href.partition("#")
    if not path:
        src = page.src
    else:
        t = (DOCS / page.src).parent.joinpath(path).resolve()
        if not t.is_relative_to(DOCS):
            return None
        src = t.relative_to(DOCS).as_posix()
    return f"{src}#{frag}" if frag else src


def check_links(pages: list[Page], probs: Problems) -> None:
    by_src = {p.src: p for p in pages}
    for p in pages:
        for href, line in p.links:
            where = f"{p.src}:{line}"
            if re.match(r"^(https?|mailto):", href):
                if href.startswith(SITE):
                    probs.add(
                        "links",
                        where,
                        f"link to the site with a relative .md link, not {href}",
                    )
                continue
            path, _, frag = href.partition("#")
            if path:
                target = (DOCS / p.src).parent.joinpath(path).resolve()
                rel = (
                    target.relative_to(DOCS).as_posix()
                    if target.is_relative_to(DOCS)
                    else None
                )
                if rel in by_src:
                    page = by_src[rel]
                elif not target.exists():
                    probs.add("links", where, f"`{href}` points to nothing")
                    continue
                elif (
                    target.suffix == ".md"
                    and target.is_relative_to(DOCS)
                    and not str(rel).startswith(("notes/", "assets/"))
                ):
                    probs.add(
                        "links",
                        where,
                        f"`{href}` is a docs page that is not in the site navigation",
                    )
                    continue
                else:
                    page = None
            else:
                page = p
            if frag and page is not None:
                ids = {h.id for h in page.headings} | {a for a, _ in page.aliases}
                if frag not in ids:
                    probs.add(
                        "links", where, f"`{href}`: no heading `#{frag}` on {page.src}"
                    )


def check_redirects(pages: list[Page], probs: Problems) -> None:
    committed = (
        (DOCS / "urls.txt").read_text().split() if (DOCS / "urls.txt").exists() else []
    )
    now = set(url_list(pages))
    moved = {old for old, _ in redirects()}
    for old in committed:
        if old not in now and old not in moved:
            probs.add(
                "redirects",
                "docs/urls.txt",
                f"`{old}` left the site: add `{old} <new home>` to docs/redirects.txt",
            )
    for new in sorted(now - set(committed)):
        probs.add(
            "redirects",
            "docs/urls.txt",
            f"`{new}` is not in the URL list: run `uv run python docs/build.py urls --write`",
        )
    for old, new in redirects():
        page, _, anchor = new.partition("#")
        target = next((p for p in pages if (p.url or "/") == (page or "/")), None)
        if target is None or (anchor and anchor not in {h.id for h in target.headings}):
            probs.add(
                "redirects",
                "docs/redirects.txt",
                f"`{old}` redirects to `{new}`, which does not exist",
            )


def check_nav(pages: list[Page], probs: Problems) -> None:
    listed = {p.src for p in pages}
    for f in DOCS.rglob("*.md"):
        rel = f.relative_to(DOCS).as_posix()
        if rel not in listed and not rel.startswith(("notes/", "assets/")):
            probs.add(
                "links",
                rel,
                "page is not in NAV (add it, or move it under docs/notes/)",
            )
    for p in pages:
        if not p.title:
            probs.add("links", p.src, "page has no `# Title`")


def run_checks() -> Problems:
    r, pages = load()
    probs = Problems()
    check_nav(pages, probs)
    check_examples(pages, probs)
    check_coverage(pages, probs)
    check_crosslinks(pages, r, probs)
    check_links(pages, probs)
    check_redirects(pages, probs)
    return probs


def main() -> None:
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    sub = ap.add_subparsers(dest="cmd", required=True)
    b = sub.add_parser("build")
    b.add_argument("--out", type=Path, default=ROOT / "_site")
    sub.add_parser("check")
    u = sub.add_parser("urls")
    u.add_argument("--write", action="store_true")
    args = ap.parse_args()
    if args.cmd == "build":
        build(args.out)
    elif args.cmd == "check":
        probs = run_checks()
        print("\n".join(probs) if probs else "docs: all checks pass")
        sys.exit(1 if probs else 0)
    else:
        _, pages = load()
        text = "\n".join(url_list(pages)) + "\n"
        if args.write:
            (DOCS / "urls.txt").write_text(text)
        print(text, end="")


if __name__ == "__main__":
    main()
