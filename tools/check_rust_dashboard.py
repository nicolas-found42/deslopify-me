#!/usr/bin/env python3
"""Compare deterministic Python and Rust run-dashboard frames at five terminal sizes."""

from __future__ import annotations

import argparse
import asyncio
import os
import re
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SIZES = [(233, 45), (190, 60), (102, 24), (48, 18), (24, 15)]
SECTIONS = [
    None,
    "header",
    "text",
    "latest",
    "clean",
    "spotlight",
    "params",
    "lanes",
    "funnel",
    "writers",
    "log",
]
TEXT_VIEWS = {
    "text": "source",
    "latest": "latest",
    "clean": "clean",
    "spotlight": "source",
}
SGR_OR_MOVE = re.compile(r"\x1b\[([0-9;]*)([Hm])")


async def export_reference(output: Path) -> None:
    # The docs fixture supplies a fixed wall clock, an isolated configuration directory,
    # disabled animation, and a local model catalog.
    sys.path.insert(0, str(ROOT / "docs"))
    import screenshots as fixture

    from ui.app import Dashboard

    async def record(state, thread, scenario, sections):
        run = fixture.Run(state, thread, {}, output, fixture.SRC)
        app = fixture.DeslopApp(
            fixture.Settings(team=[]), state.source_text, launcher=lambda *_: None
        )
        async with app.run_test(size=SIZES[0]) as pilot:
            screen = fixture.RunScreen(run)
            screen.finished = scenario == "done"
            await app.push_screen(screen)
            dashboard = screen.query_one(Dashboard)
            for width, height in SIZES:
                await pilot.resize_terminal(width, height)
                for section in sections:
                    if scenario != "parts" and width == 233 and section is not None:
                        continue
                    if section in TEXT_VIEWS:
                        state.diff_mode = TEXT_VIEWS[section]
                        state.spotlight = 1 if section == "spotlight" else None
                        dashboard.show_section("text")
                    else:
                        state.diff_mode = "source"
                        state.spotlight = None
                        dashboard.show_section(section)
                    screen.update_shortcuts()
                    await pilot.pause()
                    painted = screen._compositor.render_full_update().render_segments(
                        app.console
                    )
                    key = section or "overview"
                    path = output / f"py-{scenario}-{width}x{height}-{key}.ansi"
                    path.write_bytes(painted.replace("\n", "\r\n").encode())

    release = threading.Event()
    thread = threading.Thread(target=release.wait, daemon=True)
    thread.start()
    try:
        await record(fixture.run_state(), thread, "busy", SECTIONS)
        parts = fixture.run_state()
        tail = "Keep the second part stable. Leave its closing sentence alone."
        parts.units = [
            {
                "key": "opening",
                "name": "Opening",
                "source": fixture.SRC,
                "text": fixture.BEST,
                "prev_text": fixture.PREV,
                "change": parts.change,
                "scores": parts.scores,
                "words": fixture.tui.word_count(fixture.BEST),
                "mean": 0.582,
                "n_fail": 6,
                "wins": 2,
                "stagnant": 1,
                "done": False,
                "passed": False,
                "confirmed": False,
                "history": [[14, 0.3], [6, 0.582]],
                "changed_at": fixture.NOW - 2,
                "archive": [{"text": fixture.BEST}],
            },
            {
                "key": "close",
                "name": "Close",
                "source": tail,
                "text": tail,
                "prev_text": "",
                "scores": {key: 1.0 for key in parts.scores},
                "words": fixture.tui.word_count(tail),
                "mean": 1.0,
                "n_fail": 0,
                "wins": 0,
                "stagnant": 0,
                "done": True,
                "passed": True,
                "confirmed": True,
                "why": "All mandatory parameters passed.",
                "history": [],
                "archive": [],
            },
        ]
        parts.n_units = len(parts.units)
        parts.source_text = f"{fixture.SRC}\n\n{tail}"
        parts.text = f"{fixture.BEST}\n\n{tail}"
        parts.prev_text = f"{fixture.PREV}\n\n{tail}"
        parts.win["unit"] = "Opening"
        for candidate in parts.cands:
            candidate.unit = "Opening" if candidate.k % 2 == 0 else "Close"
        await record(parts, thread, "parts", [None, "units"])
    finally:
        release.set()
        thread.join()
    state = fixture.run_state()
    state.status = "done"
    state.phase = "finished"
    state.finished_at = fixture.NOW
    state.success = True
    state.outcome = "PASS: synthetic result"
    state.outcome_code = "PASS"
    await record(state, thread, "done", ["result"])


def cells(frame: bytes, width: int, height: int, *, glyphs_only: bool) -> list:
    from rich.cells import split_graphemes

    # Each row in these full-frame paints has an absolute position. Normalize
    # redundant styling segments while retaining what the terminal shows.
    screen = [[None] * width for _ in range(height)]
    row = column = position = 0
    style: list[int] = []

    def write(text: str) -> None:
        nonlocal column
        assert "\x1b" not in text
        text = text.strip("\r\n")
        spans, _ = split_graphemes(text)
        for lo, hi, size in spans:
            token = text[lo:hi]
            ink = token if glyphs_only else (token, tuple(style))
            if not size:
                continue
            screen[row][column] = ink
            for offset in range(1, size):
                screen[row][column + offset] = ()
            column += size

    text = frame.decode()
    for match in SGR_OR_MOVE.finditer(text):
        write(text[position : match.start()])
        code, operation = match.groups()
        if operation == "H":
            row, column = (int(part) - 1 for part in code.split(";"))
        else:
            style = [] if code in {"", "0"} else list(map(int, code.split(";")))
        position = match.end()
    write(text[position:])
    assert all(cell is not None for line in screen for cell in line)
    return screen


def compare(output: Path, checks: list[str], mode: str) -> int:
    failures = 0
    for key in checks:
        reference = (output / f"py-{key}.ansi").read_bytes()
        candidate = (output / f"rs-{key}.ansi").read_bytes()
        status = "PASS"
        if reference != candidate:
            if mode == "bytes":
                offset = next(
                    (i for i, (a, b) in enumerate(zip(reference, candidate)) if a != b),
                    min(len(reference), len(candidate)),
                )
                status = (
                    f"FAIL at byte {offset} "
                    f"({len(reference)} reference, {len(candidate)} native)"
                )
            else:
                size = key.split("-")[1]
                width, height = map(int, size.split("x"))
                a, b = (
                    cells(paint, width, height, glyphs_only=mode == "glyphs")
                    for paint in (reference, candidate)
                )
                delta = sum(x != y for ar, br in zip(a, b) for x, y in zip(ar, br))
                if delta:
                    status = f"FAIL ({delta} cells differ)"
        print(f"{status}  {key}")
        failures += status.startswith("FAIL")
    print(f"{len(checks) - failures}/{len(checks)} dashboard frames matched by {mode}")
    return int(bool(failures))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--comparison", choices=["bytes", "cells", "glyphs"], default="bytes"
    )
    parser.add_argument(
        "--section", choices=[*filter(None, SECTIONS), "overview", "result"]
    )
    parser.add_argument(
        "--artifacts", type=Path, help="directory for paired ANSI captures"
    )
    args = parser.parse_args()

    checks = [
        f"{'done' if key == 'result' else 'busy'}-{width}x{height}-{key}"
        for width, height in SIZES
        for key in [section or "overview" for section in SECTIONS] + ["result"]
        if args.section in {None, key} and (width != 233 or key == "overview")
    ]
    checks.extend(
        f"parts-{width}x{height}-{key}"
        for width, height in SIZES
        for key in ("overview", "units")
        if args.section in {None, key}
    )
    os.environ.update(TERM="xterm-256color", COLORTERM="truecolor")

    def run(output: Path) -> int:
        output.mkdir(parents=True, exist_ok=True)
        asyncio.run(export_reference(output))
        subprocess.run(
            ["cargo", "test", "--lib", "export_dashboard_fixture", "--", "--ignored"],
            cwd=ROOT,
            env={**os.environ, "DESLOP_DASHBOARD_FIXTURE": str(output.resolve())},
            check=True,
        )
        return compare(output, checks, args.comparison)

    if args.artifacts is not None:
        return run(args.artifacts)
    with tempfile.TemporaryDirectory(prefix="deslop-dashboard-") as temp:
        return run(Path(temp))


if __name__ == "__main__":
    raise SystemExit(main())
