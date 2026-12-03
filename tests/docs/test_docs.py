"""The docs site: every check passes on the real docs, and each check goes red on the violation it exists to catch."""

import importlib.util
import shutil
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]


def load_build(docs: Path):
    spec = importlib.util.spec_from_file_location(
        "docs_build_under_test", ROOT / "docs" / "build.py"
    )
    mod = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = mod
    spec.loader.exec_module(mod)
    mod.DOCS = docs
    return mod


@pytest.fixture
def docs(tmp_path):
    """A writable copy of docs/, and the builder pointed at it."""
    copy = tmp_path / "docs"
    shutil.copytree(ROOT / "docs", copy, ignore=shutil.ignore_patterns("notes"))
    (copy / "notes").symlink_to(ROOT / "docs" / "notes")
    return copy, load_build(copy)


def edit(path: Path, old: str, new: str) -> None:
    text = path.read_text()
    assert old in text, f"fixture text not found in {path.name}: {old!r}"
    path.write_text(text.replace(old, new, 1))


def test_every_docs_check_passes():
    problems = load_build(ROOT / "docs").run_checks()
    assert not problems, "\n".join(problems)


def test_the_site_builds_every_page(docs, tmp_path):
    copy, build = docs
    build.build(tmp_path / "site")
    pages = build.all_pages()
    for p in pages:
        html = (tmp_path / "site" / p.url / "index.html").read_text()
        assert (
            "<title>" in html
            and "{" not in html.split("<article>")[0].split("</head>")[1]
        )
    assert (tmp_path / "site" / "assets" / "site.css").exists() and (
        tmp_path / "site" / ".nojekyll"
    ).exists()


def test_examples_check_parses_every_command_with_the_real_parser(docs):
    copy, build = docs
    edit(
        copy / "reference/cli.md",
        "uv run deslop.py draft.md --budget 0.50",
        "uv run deslop.py draft.md --budjet 0.50",
    )
    assert any("--budjet" in p and "[examples]" in p for p in build.run_checks())


def test_coverage_check_needs_an_entry_for_every_option_and_parameter(docs):
    copy, build = docs
    edit(copy / "reference/cli.md", "### `--polish`", "### Polish")
    edit(
        copy / "reference/parameters.md",
        "Floor **0.30** (proxy corpus floor)",
        "Floor **0.31** (proxy corpus floor)",
    )
    problems = build.run_checks()
    assert any("`--polish` has no entry" in p for p in problems)
    assert any("must state the current floor" in p for p in problems)


def test_coverage_check_rejects_an_entry_for_nothing(docs):
    copy, build = docs
    edit(
        copy / "reference/cli.md",
        "### `--threshold`",
        "### `--threshold`\n\nSee [floors](../learn/parameters.md#floors).\n\n### `--fast`",
    )
    assert any("entry `--fast` names nothing" in p for p in build.run_checks())


def test_cross_link_check_needs_every_mention_linked(docs):
    copy, build = docs
    edit(
        copy / "learn/limits.md",
        "| budget | [`--budget`](../reference/cli.md#--budget) |",
        "| budget | `--budget` |",
    )
    assert any("`--budget` must link to its entry" in p for p in build.run_checks())


def test_link_check_catches_a_missing_anchor(docs):
    copy, build = docs
    edit(
        copy / "learn/why.md",
        "[parameters](parameters.md)",
        "[parameters](parameters.md#no-such-heading)",
    )
    assert any("no heading `#no-such-heading`" in p for p in build.run_checks())


def test_a_url_that_leaves_the_site_needs_a_redirect(docs):
    copy, build = docs
    edit(copy / "learn/search.md", "## Patience", "## Patience settings")
    problems = build.run_checks()
    assert any("`learn/search/#patience` left the site" in p for p in problems)
    (copy / "redirects.txt").write_text(
        "learn/search/#patience learn/search/#patience-settings\n"
    )
    build.run_checks()
    assert not any("left the site" in p for p in build.run_checks())
