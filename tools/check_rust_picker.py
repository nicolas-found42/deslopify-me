"""Exercise the writer picker and compare saved preferences through real terminal sessions."""

from __future__ import annotations

import argparse
import json
import os
import re
import selectors
import sys
import tempfile
import time
from pathlib import Path

from check_rust_edit import KEY, REFERENCE_BOOTSTRAP, SCENARIOS, WRITER, serve
from check_rust_tui import ROOT, Step, Terminal, environment, open_terminal

UNPRICED = "parity/unpriced"
DRAFT = "The study included 24 participants."
CATALOG = [
    {
        "id": WRITER,
        "name": "Synthetic writer",
        "context_length": 4096,
        "pricing": {"prompt": "0.00000005", "completion": "0.00000008"},
    },
    {"id": UNPRICED, "name": "Unpriced writer", "context_window": 8192},
]
WRITER_ROW = {
    "provider": "openrouter",
    "model": WRITER,
    "price_in": 0.004,
    "price_out": 0.044,
    "unmetered": False,
}
FALLBACK_ROW = {
    "provider": "groq",
    "model": UNPRICED,
    "price_in": 0.25,
    "price_out": 1.75,
    "unmetered": False,
}
ROWS, COLS = 48, 150
ESCAPES = re.compile(r"(\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\))")
SCROLL_DOWN = b"\x1b[<65;80;45M"


class Screen:
    """Track absolute terminal writes so clicks follow the labels on screen."""

    def __init__(self, artifacts: Path | None = None, prefix: str = "") -> None:
        self.rows = [[(" ", "")] * COLS for _ in range(ROWS)]
        self.column = self.row = 0
        self.style = ""
        self.artifacts = artifacts
        self.prefix = prefix
        self.checkpoints: dict[str, int] = {}

    def update(self, output: bytes) -> None:
        for part in ESCAPES.split(output.decode("utf-8", errors="replace")):
            if part.startswith("\x1b"):
                if part.endswith(("H", "f")):
                    row, column = (part[2:-1].split(";") + ["", ""])[:2]
                    self.row = int(row or 1) - 1
                    self.column = int(column or 1) - 1
                elif part.startswith("\x1b[") and part.endswith("m"):
                    self.style = part[2:-1] if part[2:-1] not in {"", "0"} else ""
                continue
            for character in part:
                if character == "\r":
                    self.column = 0
                elif character == "\n":
                    self.row += 1
                elif character >= " ":
                    if 0 <= self.row < ROWS and 0 <= self.column < COLS:
                        self.rows[self.row][self.column] = (character, self.style)
                    self.column += 1

    def step(
        self,
        terminal: Terminal,
        name: str,
        keys: bytes = b"",
        marker: bytes = b"",
        *,
        quiet: float = 0.15,
    ) -> None:
        artifact = None
        if self.artifacts is not None:
            checkpoint = self.prefix + re.sub(r"[^a-z0-9]+", "-", name.lower()).strip(
                "-"
            )
            count = self.checkpoints.get(checkpoint, 0)
            self.checkpoints[checkpoint] = count + 1
            files = self.artifacts / (
                f"{checkpoint}-{count + 1}" if count else checkpoint
            )
            artifact = files.with_suffix(".ansi")
        self.update(
            terminal.step(Step(name, keys, marker=marker, quiet=quiet), artifact)
        )
        if artifact is not None:
            files.with_suffix(".txt").write_text(
                "\n".join(
                    "".join(cell for cell, _ in row).rstrip() for row in self.rows
                ),
                encoding="utf-8",
            )
            files.with_suffix(".cells").write_text(
                "\n".join(
                    json.dumps(row, separators=(",", ":"), ensure_ascii=False)
                    for row in self.rows
                ),
                encoding="utf-8",
            )

    def locate(self, label: str) -> tuple[int, int] | None:
        for y, row in enumerate(self.rows, start=1):
            x = "".join(cell for cell, _ in row).find(label)
            if x >= 0:
                return x + 1, y
        return None

    def click(
        self, terminal: Terminal, label: str, marker: bytes, *, scroll: bool = False
    ) -> None:
        for attempt in range(6):
            position = self.locate(label)
            if position:
                x, y = position
                keys = f"\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m".encode()
                self.step(terminal, f"click {label}", keys, marker)
                return
            if not scroll or attempt == 5:
                break
            self.step(terminal, f"scroll to {label}", SCROLL_DOWN)
        raise AssertionError(f"{label!r} did not appear on the terminal")


def wait_for_preferences(terminal: Terminal, path: Path) -> bytes:
    """Drain the PTY during startup and return once the app has saved its settings."""
    terminal.master.write(b"\x12")
    deadline = time.monotonic() + 12
    with selectors.DefaultSelector() as selector:
        selector.register(terminal.master, selectors.EVENT_READ)
        while time.monotonic() < deadline:
            contents = path.read_bytes()
            try:
                if json.loads(contents).get("settings_version") == 2:
                    return contents
            except json.JSONDecodeError:
                pass  # A reference write can be in progress.
            if selector.select(0.1) and not os.read(terminal.master.fileno(), 65536):
                break
    raise AssertionError("Starting the run did not save version 2 preferences")


def launch_settings(
    work: Path, executable: Path | None, python: Path, source: Path, base: str
) -> tuple[list[str], dict[str, str]]:
    flags = ["--here", "--out-dir", str(work / "run")]
    command = (
        [str(executable), *flags]
        if executable
        else [str(python), "-sB", "-c", REFERENCE_BOOTSTRAP, base, str(source), *flags]
    )
    env = environment(work) | {
        "OPENROUTER_API_KEY": KEY,
        "GROQ_API_KEY": KEY,
        "DESLOP_TEST_OPENROUTER_BASE": base,
        "DESLOP_TEST_GROQ_BASE": base + "/groq",
        "HTTP_PROXY": base,
        "HTTPS_PROXY": base,
        "ALL_PROXY": base,
        "NO_PROXY": "127.0.0.1,localhost",
    }
    return command, env


def trial(
    work: Path,
    executable: Path | None,
    python: Path,
    source: Path,
    artifacts: Path | None,
) -> bytes:
    work.mkdir()
    if artifacts is not None:
        artifacts.mkdir(parents=True, exist_ok=True)
    path = work / "config" / "deslopify-me" / "settings.json"
    path.parent.mkdir(parents=True)
    previous = WRITER_ROW | {"price_in": 0.055, "price_out": 2.55}
    path.write_text(
        json.dumps(
            {"team": [previous] * 2, "escalate": WRITER_ROW, "audience": "fixture"}
        ),
        encoding="utf-8",
    )
    (work / "draft.txt").write_text(DRAFT + "\n", encoding="utf-8")

    with serve(SCENARIOS[0], catalog=CATALOG) as (base, backend):
        command, env = launch_settings(work, executable, python, source, base)
        with open_terminal(command, work, env, (ROWS, COLS)) as terminal:
            screen = Screen(artifacts)
            screen.step(terminal, "setup", marker=b"Text to edit")
            screen.step(
                terminal, "open writer picker", b"\x0e", b"Prices per million tokens"
            )
            screen.step(terminal, "filter existing writer", b"parity/w", b"1 match")
            assert screen.locate("●"), (
                "The existing writer should be marked on the team"
            )
            screen.step(terminal, "add a copy", b"\x13", b"3 writers on the team")
            screen.click(
                terminal, "Choose writer", b"Choose a fallback writer", scroll=True
            )
            screen.step(terminal, "picker menu", b"\x1bOP", b"Choose provider")
            screen.step(terminal, "provider list", b"\r", b"API key found")
            screen.step(terminal, "highlight Groq", b"\x1b[B")
            screen.step(
                terminal, "choose Groq and load its catalog", b"\r", b"Groq", quiet=0.30
            )
            screen.step(
                terminal, "filter unpriced Groq writer", b"parity/u", b"1 match"
            )
            screen.step(terminal, "focus unpriced result", b"\r", UNPRICED.encode())
            assert screen.locate("Unknown"), (
                "Unknown prices should be visible before choosing"
            )
            screen.step(terminal, "choose unpriced fallback", b"\r", b"Set model price")
            screen.step(terminal, "enter invalid price", b"fixture-invalid")
            screen.step(
                terminal,
                "reject invalid price",
                b"\r",
                b"Enter two prices of zero or more",
            )
            screen.step(terminal, "clear price field", b"\x15")
            screen.step(terminal, "enter valid price", b"0.25,1.75")
            screen.step(terminal, "accept price", b"\r", b"Writer team")
            screen.step(terminal, "open draft prompt", b"\x0f", b"Open a text file")
            screen.step(terminal, "type draft path", b"draft.txt")
            screen.step(terminal, "load draft", b"\r", DRAFT.encode())
            contents = wait_for_preferences(terminal, path)

        values = json.loads(contents)
        assert values["team"] == [WRITER_ROW] * 3, values["team"]
        assert values["escalate"] == FALLBACK_ROW, values["escalate"]
        assert values["audience"] == "fixture", values["audience"]

        with open_terminal(command, work, env, (ROWS, COLS)) as terminal:
            screen = Screen(artifacts, "saved-")
            screen.step(terminal, "reopen setup", marker=b"Text to edit")
            screen.click(terminal, "Writer team", b"3 writers on the team")
            for _ in range(5):
                if screen.locate("groq:" + UNPRICED) and screen.locate(
                    "$0.25 input, $1.75 output"
                ):
                    break
                screen.step(terminal, "scroll to saved fallback settings", SCROLL_DOWN)
            assert screen.locate("groq:" + UNPRICED), (
                "Saved fallback is missing from setup"
            )
            assert screen.locate("$0.25 input, $1.75 output"), (
                "Saved price is missing from setup"
            )
            terminal.step(Step("quit reopened setup", b"\x11", exits=True))

        assert not backend.errors, backend.errors
        listed = {item.path for item in backend.exchanges if item.method == "GET"}
        assert listed == {"/v1/models", "/groq/v1/models"}, listed
        return contents


def check_open_at_small_sizes(
    directory: Path,
    executable: Path | None,
    python: Path,
    source: Path,
    artifacts: Path,
) -> int:
    results = []
    for rows, columns in [(18, 80), (10, 34)]:
        pair = []
        for name, runner in [("reference", None), ("candidate", executable)]:
            work = directory / f"{columns}x{rows}-{name}"
            work.mkdir()
            with serve(SCENARIOS[0], catalog=CATALOG) as (base, backend):
                command, env = launch_settings(work, runner, python, source, base)
                with open_terminal(command, work, env, (rows, columns)) as terminal:
                    terminal.step(Step("setup", marker=b"Text to edit", quiet=0.15))
                    dest = artifacts / f"{columns}x{rows}-{name}.ansi"
                    pair.append(
                        terminal.step(
                            Step(
                                "open picker", b"\x0e", marker=b"2 models", quiet=0.15
                            ),
                            dest,
                        )
                    )
                assert not backend.errors, backend.errors
        same = pair[0] == pair[1]
        results.append(same)
        print(
            f"{'PASS' if same else 'FAIL'}  {columns}×{rows} picker open ({len(pair[0])} and {len(pair[1])} bytes)"
        )
    print(f"{sum(results)}/{len(results)} narrow picker openings matched by bytes")
    return int(not all(results))


PICKER_PAINTS = [
    "open-writer-picker",
    "filter-existing-writer",
    "click-choose-writer",
    "picker-menu",
    "provider-list",
    "highlight-groq",
    "choose-groq-and-load-its-catalog",
    "filter-unpriced-groq-writer",
    "focus-unpriced-result",
]

PRICE_PAINTS = [
    "choose-unpriced-fallback",
    "enter-invalid-price",
    "reject-invalid-price",
    "clear-price-field",
    "enter-valid-price",
    "accept-price",
]


def compare_paints(reference: Path, candidate: Path, mode: str) -> int:
    suffix = {"glyphs": "txt", "cells": "cells", "bytes": "ansi"}[mode]
    failures = 0
    for name in PICKER_PAINTS + PRICE_PAINTS:
        a, b = (
            (directory / f"{name}.{suffix}").read_bytes()
            for directory in (reference, candidate)
        )
        if a == b:
            print(f"PASS  {name}")
        else:
            offset = next(
                (i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b))
            )
            transport = ""
            if mode == "bytes" and a.replace(b"\r\r\n", b"\r\n") == b.replace(
                b"\r\r\n", b"\r\n"
            ):
                transport = " (extra carriage return only)"
            print(
                f"FAIL  {name}: offset {offset}, lengths {len(a)} and {len(b)}{transport}"
            )
            failures += 1
    total = len(PICKER_PAINTS) + len(PRICE_PAINTS)
    print(f"{total - failures}/{total} picker workflow checkpoints matched by {mode}")
    return bool(failures)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "rust",
        type=Path,
        nargs="?",
        default=ROOT / "target/debug/deslop",
        help="deslop binary built with --features parity-fixtures",
    )
    parser.add_argument("--reference-python", type=Path, default=Path(sys.executable))
    parser.add_argument("--reference-source", type=Path, default=ROOT / "src")
    parser.add_argument(
        "--artifacts", type=Path, help="write ANSI and terminal cells for each step"
    )
    parser.add_argument("--comparison", choices=["glyphs", "cells", "bytes"])
    parser.add_argument(
        "--open-only",
        action="store_true",
        help="compare raw picker open at 80×18 and 34×10",
    )
    parser.add_argument(
        "--self-check",
        action="store_true",
        help="compare two Python reference sessions",
    )
    args = parser.parse_args()
    rust = args.rust.resolve()
    if not args.self_check and (not rust.is_file() or not os.access(rust, os.X_OK)):
        parser.error(f"missing executable {rust}")
    python = args.reference_python.absolute()
    source = args.reference_source.resolve()
    with tempfile.TemporaryDirectory(prefix="deslop-picker-parity-") as temp:
        directory = Path(temp)
        if args.open_only:
            captures = args.artifacts or directory / "captures"
            captures.mkdir(parents=True, exist_ok=True)
            return check_open_at_small_sizes(
                directory, None if args.self_check else rust, python, source, captures
            )
        artifacts = args.artifacts or (
            directory / "captures" if args.comparison else None
        )
        reference_paints = artifacts / "reference" if artifacts else None
        candidate_paints = (
            artifacts / ("reference-again" if args.self_check else "rust")
            if artifacts
            else None
        )
        reference = trial(
            directory / "reference", None, python, source, reference_paints
        )
        native = trial(
            directory / "candidate",
            None if args.self_check else rust,
            python,
            source,
            candidate_paints,
        )
        assert reference == native, (
            f"Preference bytes differ:\nReference: {reference!r}\nRust: {native!r}"
        )
        print(
            f"Picker parity passed. Saved and reopened {len(native)} identical preference bytes."
        )
        if args.comparison:
            return compare_paints(reference_paints, candidate_paints, args.comparison)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
