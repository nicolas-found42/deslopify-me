"""Compare the original and Rust terminal output with synthetic, offline input.

Build the Rust commands, then run this file with the path to their bin directory.
Use --self-check to run the reference twice and check the terminal fixtures.
"""

from __future__ import annotations

import argparse
import errno
import hashlib
import json
import os
import pty
import re
import selectors
import shutil
import signal
import subprocess
import sys
import tempfile
import termios
import time
from contextlib import contextmanager
from dataclasses import dataclass, replace
from pathlib import Path
from typing import BinaryIO

from rich.cells import cell_len

ROOT = Path(__file__).resolve().parents[1]
TIMEOUT = 12.0
QUIET = 0.45
CSI = re.compile(rb"\x1b\[[0-?]*[ -/]*[@-~]")
TERMINAL_SEQUENCE = re.compile(
    r"(\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\))"
)


class SettledFrame:
    """Apply the absolute cursor, newline, and style writes used by these fixtures."""

    def __init__(self, rows: int = 48, columns: int = 150) -> None:
        self.cells: list[list[tuple[str, str]]] = []
        self.row = self.column = 0
        self.style = ""
        self.resize(rows, columns)

    def resize(self, rows: int, columns: int) -> None:
        self.height = rows or 25
        self.width = columns or 80
        current = self.cells
        self.cells = [[(" ", "")] * self.width for _ in range(self.height)]
        for y, row in enumerate(current[: self.height]):
            clipped = row[: self.width]
            self.cells[y][: len(clipped)] = clipped

    def update(self, data: bytes) -> None:
        for part in TERMINAL_SEQUENCE.split(data.decode("utf-8", errors="replace")):
            if part.startswith("\x1b"):
                if part.startswith("\x1b[") and part.endswith(("H", "f")):
                    row, column = (part[2:-1].split(";") + ["", ""])[:2]
                    self.row = int(row or 1) - 1
                    self.column = int(column or 1) - 1
                elif part.startswith("\x1b[") and part.endswith("m"):
                    sgr = part[2:-1]
                    self.style = "" if sgr in {"", "0"} else sgr
                continue
            for character in part:
                if character == "\r":
                    self.column = 0
                elif character == "\n":
                    self.row += 1
                    self.column = 0
                elif character >= " ":
                    self.put(character)

    def put(self, character: str) -> None:
        width = cell_len(character)
        if 0 <= self.row < self.height and 0 <= self.column < self.width:
            row = self.cells[self.row]
            if width == 0 and self.column > 0:
                start = self.column - 1
                if row[start][0] == "" and start > 0:
                    start -= 1
                text, style = row[start]
                row[start] = (text + character, style)
            elif width > 0:
                row[self.column] = (character, self.style)
                if width > 1 and self.column + 1 < self.width:
                    row[self.column + 1] = ("", self.style)
        self.column += width

    def snapshot(self, comparison: str) -> bytes:
        if comparison == "cells":
            lines = (
                json.dumps(row, ensure_ascii=False, separators=(",", ":"))
                for row in self.cells
            )
        else:
            lines = (
                "".join(character for character, _ in row).rstrip()
                for row in self.cells
            )
        return "\n".join(lines).encode("utf-8")


@dataclass
class Step:
    name: str
    keys: bytes = b""
    size: tuple[int, int] | None = None
    marker: bytes = b""
    exits: bool = False
    quiet: float = QUIET


@dataclass
class Terminal:
    master: BinaryIO
    child: subprocess.Popen[bytes]

    def step(self, step: Step, artifact: Path | None = None) -> bytes:
        if step.size:
            rows, cols = step.size
            termios.tcsetwinsize(self.master, (rows, cols))
            self.child.send_signal(signal.SIGWINCH)
        if step.keys:
            self.master.write(step.keys)

        data = bytearray()
        deadline = time.monotonic() + TIMEOUT
        with selectors.DefaultSelector() as selector:
            selector.register(self.master, selectors.EVENT_READ)
            while time.monotonic() < deadline:
                ready = selector.select(step.quiet)
                if not ready:
                    if (
                        data
                        and not step.exits
                        and (step.marker in data or step.marker in CSI.sub(b"", data))
                    ):
                        if artifact:
                            artifact.write_bytes(data)
                        return bytes(data)
                    continue
                try:
                    chunk = os.read(self.master.fileno(), 65536)
                except OSError as error:
                    # Linux reports PTY closure as EIO. macOS returns EOF.
                    if error.errno != errno.EIO:
                        raise
                    chunk = b""
                if not chunk:
                    status = self.child.wait(timeout=2)
                    if artifact:
                        artifact.write_bytes(data)
                    if step.exits and status == 0:
                        return bytes(data)
                    raise RuntimeError(
                        f"{step.name}: exited early with status {status}"
                    )
                data.extend(chunk)
        if artifact:
            artifact.write_bytes(data)
        raise RuntimeError(f"{step.name}: timeout, captured {len(data)} bytes")


@contextmanager
def open_terminal(
    command: list[str],
    cwd: Path,
    env: dict[str, str],
    size: tuple[int, int] = (48, 150),
    *,
    translate_newlines: bool = True,
):
    master_fd, slave_fd = pty.openpty()
    with os.fdopen(master_fd, "r+b", buffering=0) as master:
        try:
            termios.tcsetwinsize(slave_fd, size)
            if not translate_newlines:
                attributes = termios.tcgetattr(slave_fd)
                attributes[1] &= ~termios.ONLCR
                termios.tcsetattr(slave_fd, termios.TCSANOW, attributes)
            child = subprocess.Popen(
                command,
                stdin=slave_fd,
                stdout=slave_fd,
                stderr=slave_fd,
                cwd=cwd,
                env=env,
                start_new_session=True,
            )
        finally:
            os.close(slave_fd)
        try:
            yield Terminal(master, child)
        finally:
            if child.poll() is None:
                child.kill()
                child.wait(timeout=2)


def environment(cwd: Path) -> dict[str, str]:
    return {
        "PATH": os.defpath,
        "HOME": str(cwd),
        "XDG_CONFIG_HOME": str(cwd / "config"),
        "XDG_CACHE_HOME": str(cwd / "cache"),
        "LANG": "C.UTF-8",
        "TZ": "UTC",
        "TERM": "xterm-256color",
        "COLORTERM": "truecolor",
        "TEXTUAL_ANIMATIONS": "none",
        "PYTHONHASHSEED": "1",
        "PYTHONUTF8": "1",
    }


def setup_fixture(cwd: Path) -> None:
    (cwd / "draft.txt").write_text("An offline terminal draft.\n", encoding="utf-8")
    (cwd / "invalid.txt").write_bytes(b"\xff")
    done = cwd / "sample" / "a-finished"
    done.mkdir(parents=True)
    (cwd / "sample" / "b-queued").mkdir()
    events = [
        {
            "t": 0.0,
            "ts": 1_000.0,
            "kind": "run_start",
            "patience": 4,
            "parameters": 31,
            "units": [{"key": "u0", "name": ""}],
        },
        {"t": 1, "kind": "run_end", "outcome": "PASS", "success": True},
    ]
    (done / "events.jsonl").write_text(
        "".join(json.dumps(event) + "\n" for event in events), encoding="utf-8"
    )
    (done / "report.md").write_text("# Offline report\n", encoding="utf-8")


APP_STEPS = (
    Step("setup", marker=b"Text to edit"),
    Step("open text file", b"\x0f", marker=b"Open a text file"),
    Step("resize file dialog", size=(10, 34), marker=b"Open text file"),
    Step("cancel at narrow size", b"\x1b", marker=b"Add text to start."),
    Step("restore wide size", size=(48, 150), marker=b"Text to edit"),
    Step("reopen text file", b"\x0f", marker=b"Open a text file"),
    Step("enter invalid filename", b"invalid.txt", marker=b"invalid.txt"),
    Step("reject non-UTF-8 file", b"\r", marker=b"UTF-8 plain text"),
    Step("cancel invalid file dialog", b"\x1b"),
    Step("open another text file", b"\x0f", marker=b"Open a text file"),
    Step("enter valid filename", b"draft.txt", marker=b"draft.txt"),
    Step("load draft", b"\r", marker=b"An offline terminal draft."),
    Step("start blocked without keys", b"\x12", marker=b"OPENROUTER_API_KEY"),
    Step("open offline help", b"\x1bOP", marker=b"Connect a provider"),
    Step("close offline help", b"\x1b", marker=b"terminal draft."),
    Step("quit setup", b"\x11", exits=True),
)

WATCH_STEPS = (
    Step("watch fixture", marker=b"a-finished"),
    Step(
        "watch selects queued text", b"\x1b[B", marker=b"Follow off. Press f to follow."
    ),
    Step("watch restores follow mode", b"f", marker=b"Follow is on"),
    Step("quit watcher", b"q", exits=True),
)

SETUP_KEYS = (
    ("initial", b""),
    ("type A", b"A"),
    ("type B", b"B"),
    ("type space", b" "),
    ("type C", b"C"),
    ("type newline", b"\r"),
    ("type D", b"D"),
    ("backspace", b"\x7f"),
)

RUN_STEPS = (
    Step("automatic run result", marker=b"Save result"),
    Step("open save result", b"w", marker=b"The run folder is "),
    Step("save result", b"\r", marker=b"Saved to deslopified.txt"),
    Step("reopen save result", b"w", marker=b"The run folder is "),
    Step("ask before overwriting", b"\r", marker=b"Choose another name"),
    Step(
        "cancel overwrite",
        b"\x1b",
        marker=b"160;163;166;48;2;36;47;56mRun dashboard",
        quiet=0.18,
    ),
    Step("request save again", b"w", marker=b"The run folder is "),
    Step("show replace choices", b"\r", marker=b"Choose another name"),
    Step("select replace", b"\x1b[B", marker=b"Replace this file"),
    Step(
        "overwrite after confirmation",
        b"\r",
        marker=b"160;163;166;48;2;36;47;56mRun dashboard",
    ),
    Step("reuse result", b"u", marker=b"The study included 24 participants."),
    Step("leave after run", b"\x11", exits=True),
)


SETUP_ENVIRONMENTS = (
    ("truecolor", (48, 150), {}),
    ("fallback-size", (0, 0), {}),
    ("monochrome", (48, 150), {"NO_COLOR": "1"}),
    ("indexed", (48, 150), {"COLORTERM": None}),
    ("standard", (14, 34), {"TERM": "xterm", "COLORTERM": None}),
    ("standard", (48, 150), {"TERM": "xterm", "COLORTERM": None}),
    ("standard-lf", (48, 150), {"TERM": "xterm", "COLORTERM": None}),
    ("dumb", (48, 150), {"TERM": "dumb", "COLORTERM": None}),
    ("dumb", (24, 80), {"TERM": "dumb", "COLORTERM": None}),
    ("dumb", (9, 17), {"TERM": "dumb", "COLORTERM": None}),
    ("dumb", (50, 17), {"TERM": "dumb", "COLORTERM": None}),
    ("unknown", (14, 34), {"TERM": "unknown", "COLORTERM": None}),
    ("unknown", (32, 42), {"TERM": "unknown", "TEXTUAL_COLOR_SYSTEM": "standard"}),
)


def record_setup_startup(
    command: list[str],
    cwd: Path,
    mode: str,
    size: tuple[int, int],
    changes: dict[str, str | None],
    artifacts: Path | None,
) -> dict[str, bytes]:
    env = environment(cwd)
    for key, value in changes.items():
        if value is None:
            env.pop(key, None)
        else:
            env[key] = value
    rows, columns = size
    base = f"setup {mode} {columns}x{rows}" if mode else f"setup {columns}x{rows}"
    checkpoints = {}
    with open_terminal(
        command, cwd, env, size, translate_newlines=mode != "standard-lf"
    ) as terminal:
        for action in ("initial", "quit") if mode else ("initial",):
            name = f"{base} {action}"
            filename = name.replace(" ", "-") + ".ansi"
            step = (
                Step(name, marker=b"Text to edit", quiet=0.18)
                if action == "initial"
                else Step(name, b"\x11", exits=True, quiet=0.18)
            )
            checkpoints[name] = terminal.step(
                step, artifacts / filename if artifacts else None
            )
    return checkpoints


def repeat_setup_reference(
    command: list[str],
    cwd: Path,
    reference: dict[str, bytes],
    candidate: dict[str, bytes],
    attempts: int,
    artifacts: Path | None,
    settled_fallback: bool = False,
) -> set[str]:
    # Textual's resize timer may interleave with the first layout updates.
    # Under macOS ONLCR can also emit an extra CR at a PTY write boundary.
    # Accept only whole, unmodified startup streams observed on this platform.
    timing_cases = (("", (9, 17), {}),) + tuple(
        (mode, size, changes)
        for mode, size, changes in SETUP_ENVIRONMENTS
        if mode in {"dumb", "unknown", "fallback-size"}
        or (mode, size) == ("standard", (48, 150))
    )
    settled_matches = set()
    for mode, size, changes in timing_cases:
        rows, columns = size
        base = f"setup {mode} {columns}x{rows}" if mode else f"setup {columns}x{rows}"
        name = f"{base} initial"
        if reference[name] == candidate[name]:
            continue
        captures = [reference[name]]
        for attempt in range(1, attempts + 1):
            receipt = artifacts / f"repeat-{attempt}" if artifacts else None
            if receipt:
                receipt.mkdir(parents=True, exist_ok=True)
            repeated = record_setup_startup(command, cwd, mode, size, changes, receipt)
            if repeated[name] == candidate[name]:
                print(f"REFERENCE REPEAT {attempt}: exact match for {name}")
                reference[name] = repeated[name]
                break
            captures.append(repeated[name])
        else:
            if settled_fallback:
                actual_screen = setup_startup_screen(candidate[name], size)
                if any(
                    setup_startup_screen(capture, size) == actual_screen
                    for capture in captures
                ):
                    settled_matches.add(name)
    return settled_matches


def setup_startup_screen(
    data: bytes, size: tuple[int, int]
) -> tuple[bytes, tuple[int, int], list[str]]:
    rows, columns = size
    screen = SettledFrame(rows or 24, columns or 80)
    screen.update(data)
    controls = [
        sequence
        for sequence in TERMINAL_SEQUENCE.findall(data.decode("utf-8"))
        if not (sequence.startswith("\x1b[") and sequence[-1] in "Hfm")
    ]
    return screen.snapshot("cells"), (screen.row, screen.column), controls


def record(
    commands: tuple[list[str], list[str]],
    cwd: Path,
    suite: str = "all",
    artifacts: Path | None = None,
) -> dict[str, bytes]:
    setup_fixture(cwd)
    env = environment(cwd)
    checkpoints = {}
    suites = zip(("app", "watch"), commands, (APP_STEPS, WATCH_STEPS), strict=True)
    if artifacts:
        artifacts.mkdir(parents=True, exist_ok=True)
    if suite in {"all", "setup"}:
        for height, width in ((40, 120), (14, 34)):
            with open_terminal(commands[0], cwd, env, (height, width)) as terminal:
                for action, keys in SETUP_KEYS:
                    name = f"setup {width}x{height} {action}"
                    filename = name.replace(" ", "-") + ".ansi"
                    checkpoints[name] = terminal.step(
                        Step(
                            name,
                            keys,
                            marker=b"Text to edit" if action == "initial" else b"",
                            quiet=0.18,
                        ),
                        artifacts / filename if artifacts else None,
                    )
        for size in ((9, 17), (24, 80), (32, 42)):
            checkpoints.update(
                record_setup_startup(commands[0], cwd, "", size, {}, artifacts)
            )
        for mode, size, changes in SETUP_ENVIRONMENTS:
            checkpoints.update(
                record_setup_startup(commands[0], cwd, mode, size, changes, artifacts)
            )
    for name, command, steps in suites:
        if suite not in {"all", name}:
            continue
        with open_terminal(command, cwd, env) as terminal:
            for step in steps:
                filename = step.name.replace(" ", "-") + ".ansi"
                checkpoints[step.name] = terminal.step(
                    step, artifacts / filename if artifacts else None
                )
    return checkpoints


def record_run(
    deslop: Path | None,
    reference_source: Path,
    cwd: Path,
    artifacts: Path | None,
) -> dict[str, bytes]:
    # The edit parity fixture rejects any attempt to contact a non-loopback
    # provider. It also checks authorization and reports unsupported payloads.
    from check_rust_edit import KEY, REFERENCE_BOOTSTRAP, SCENARIOS, WRITER, serve

    scenario = next(
        scenario for scenario in SCENARIOS if scenario.name == "writer-edit"
    )
    (cwd / "input.txt").write_text(scenario.source, encoding="utf-8")
    flags = [
        "input.txt",
        "--tui",
        "--here",
        "--out-dir",
        "run",
        "--writers",
        WRITER,
        "--k",
        "1",
    ]
    if artifacts:
        artifacts.mkdir(parents=True, exist_ok=True)
    results = {}
    saved = cwd / "deslopified.txt"
    earlier = b"Do not overwrite without confirmation.\n"
    expected = scenario.output.encode("utf-8")
    with serve(scenario) as (base, fixture):
        if deslop is None:
            command = [
                sys.executable,
                "-sB",
                "-c",
                REFERENCE_BOOTSTRAP,
                base,
                str(reference_source),
                *flags,
            ]
        else:
            command = [str(deslop), *flags]
        env = environment(cwd) | {
            "OPENROUTER_API_KEY": KEY,
            "DESLOP_TEST_OPENROUTER_BASE": base,
            "HTTP_PROXY": base,
            "HTTPS_PROXY": base,
            "ALL_PROXY": base,
            "NO_PROXY": "127.0.0.1,localhost",
        }
        with open_terminal(command, cwd, env) as terminal:
            for step in RUN_STEPS:
                if step.quiet == QUIET:
                    step = replace(step, quiet=0.06)
                filename = step.name.replace(" ", "-") + ".ansi"
                try:
                    results[step.name] = terminal.step(
                        step, artifacts / filename if artifacts else None
                    )
                except RuntimeError as error:
                    if fixture.errors:
                        raise RuntimeError(
                            f"{error}. Provider fixture errors: {fixture.errors}"
                        ) from error
                    raise
                if step.name == "save result":
                    if saved.read_bytes() != expected:
                        raise RuntimeError(
                            "Saving returned different bytes from the fixture"
                        )
                    saved.write_bytes(earlier)
                if step.name == "cancel overwrite" and saved.read_bytes() != earlier:
                    raise RuntimeError("Cancel changed the earlier file")
                if (
                    step.name == "overwrite after confirmation"
                    and saved.read_bytes() != expected
                ):
                    raise RuntimeError(
                        "Confirmed replacement returned different bytes from the fixture"
                    )
        if fixture.errors:
            raise RuntimeError("Provider fixture errors: " + ", ".join(fixture.errors))
    for entry in (cwd / "run" / "input.txt", cwd / "run" / "best.txt", saved):
        results[f"file {entry.relative_to(cwd)}"] = entry.read_bytes()
        if artifacts:
            (artifacts / entry.name).write_bytes(
                results[f"file {entry.relative_to(cwd)}"]
            )
    return results


def settled(
    checkpoints: dict[str, bytes], comparison: str, artifacts: Path | None
) -> dict[str, bytes]:
    steps = {step.name: step for step in (*APP_STEPS, *RUN_STEPS, *WATCH_STEPS)}
    first_steps = {APP_STEPS[0].name, RUN_STEPS[0].name, WATCH_STEPS[0].name}
    frames = {}
    screen = SettledFrame()
    for name, data in checkpoints.items():
        setup_size = re.match(r"setup .*(\d+)x(\d+) initial$", name)
        if setup_size:
            # The terminal mode can precede the dimensions in setup checkpoints.
            columns, rows = name.split()[-2].split("x")
            screen = SettledFrame(int(rows) or 24, int(columns) or 80)
        elif name in first_steps:
            screen = SettledFrame()
        step = steps.get(name)
        if name.startswith("file ") or name.endswith(" quit") or (step and step.exits):
            if name == "leave after run" and comparison != "bytes":
                data = re.sub(
                    rb"( \xc2\xb7 \x1b\[1;92m)[0-9]{2,}:[0-5][0-9](\x1b\[0m \xc2\xb7 \$)",
                    rb"\g<1>00:00\2",
                    data,
                    count=1,
                )
            frames[name] = data
            continue
        if step and step.size:
            screen.resize(*step.size)
        screen.update(data)
        frames[name] = screen.snapshot(comparison)
        if artifacts:
            filename = name.replace(" ", "-")
            (artifacts / f"{filename}.txt").write_bytes(screen.snapshot("glyphs"))
            (artifacts / f"{filename}.cells").write_bytes(screen.snapshot("cells"))
    return frames


def compare(
    reference: dict[str, bytes],
    candidate: dict[str, bytes],
    comparison: str,
    settled_matches: set[str] | None = None,
) -> int:
    settled_matches = settled_matches or set()
    mismatches = 0
    for name, expected in reference.items():
        actual = candidate[name]
        if actual == expected:
            print(f"MATCH {name} ({len(actual)} bytes)")
            continue
        if name in settled_matches:
            print(
                f"SETTLED MATCH {name} (raw bytes differ, {len(expected)} vs {len(actual)} bytes)"
            )
            continue
        mismatches += 1
        offset = next(
            (i for i, (a, b) in enumerate(zip(expected, actual)) if a != b),
            min(len(expected), len(actual)),
        )
        expected_digest = hashlib.sha256(expected).hexdigest()
        actual_digest = hashlib.sha256(actual).hexdigest()
        print(
            f"DIFFER {name} at byte {offset}: "
            f"reference {len(expected)} bytes ({expected_digest}), "
            f"candidate {len(actual)} bytes ({actual_digest})"
        )
    matched = len(reference) - mismatches
    description = comparison
    if settled_matches:
        description = f"{matched - len(settled_matches)} by bytes, {len(settled_matches)} by settled cells"
    print(f"{matched}/{len(reference)} checkpoints match ({description})")
    return int(mismatches > 0)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument(
        "--bin-dir", type=Path, help="directory with deslop and deslop-observe"
    )
    target.add_argument("--self-check", action="store_true")
    parser.add_argument(
        "--suite",
        choices=("all", "setup", "app", "watch", "run"),
        default="all",
        help="run uses loopback providers and a Rust build with --features parity-fixtures",
    )
    parser.add_argument(
        "--artifacts",
        type=Path,
        help="write reference and candidate ANSI streams and settled frames",
    )
    parser.add_argument(
        "--comparison",
        choices=("bytes", "glyphs", "cells"),
        default="bytes",
        help="compare raw output, settled text, or settled styled cells. Settled run comparisons normalize the final summary's measured elapsed time",
    )
    parser.add_argument(
        "--startup-reference-repeats",
        type=int,
        default=0,
        help="retry a differing timing-sensitive setup startup against up to N complete Python captures on this platform",
    )
    parser.add_argument(
        "--startup-settled-fallback",
        action="store_true",
        help="after setup startup repeats, allow matching styled cells, cursor, and terminal controls for a timing-sensitive case",
    )
    args = parser.parse_args()
    if args.startup_reference_repeats < 0 or (
        args.startup_reference_repeats
        and (args.suite != "setup" or args.comparison != "bytes")
    ):
        parser.error(
            "startup reference repeats require a nonnegative count and --suite setup --comparison bytes"
        )
    if args.startup_settled_fallback and not args.startup_reference_repeats:
        parser.error("--startup-settled-fallback requires --startup-reference-repeats")
    with tempfile.TemporaryDirectory(prefix="deslop-tui-") as directory:
        root = Path(directory)
        # Match the installed command's help text and path defaults. This copy
        # intentionally excludes checkout metadata, runtime caches and run records.
        source = root / "original" / "src"
        shutil.copytree(
            ROOT / "src", source, ignore=shutil.ignore_patterns("__pycache__")
        )
        reference_commands = (
            [sys.executable, str(source / "deslop.py"), "--here"],
            [
                sys.executable,
                str(source / "observe.py"),
                "watch",
                "sample",
                "--every",
                "60",
            ],
        )
        if args.self_check:
            candidate_commands = reference_commands
        else:
            bin_dir = args.bin_dir.resolve()
            candidate_commands = (
                [str(bin_dir / "deslop"), "--here"],
                [str(bin_dir / "deslop-observe"), "watch", "sample", "--every", "60"],
            )
        cwd = root / "workspace"
        cwd.mkdir()
        artifacts = args.artifacts.resolve() if args.artifacts else None
        settled_matches = set()
        try:
            reference_artifacts = artifacts / "reference" if artifacts else None
            candidate_artifacts = artifacts / "candidate" if artifacts else None
            if args.suite == "run":
                reference = record_run(None, source, cwd, reference_artifacts)
            else:
                reference = record(
                    reference_commands, cwd, args.suite, reference_artifacts
                )
            shutil.rmtree(cwd)
            cwd.mkdir()
            if args.suite == "run":
                binary = None if args.self_check else args.bin_dir.resolve() / "deslop"
                candidate = record_run(binary, source, cwd, candidate_artifacts)
            else:
                candidate = record(
                    candidate_commands, cwd, args.suite, candidate_artifacts
                )
            if args.startup_reference_repeats:
                settled_matches = repeat_setup_reference(
                    reference_commands[0],
                    cwd,
                    reference,
                    candidate,
                    args.startup_reference_repeats,
                    artifacts / "reference-repeats" if artifacts else None,
                    args.startup_settled_fallback,
                )
        except (OSError, RuntimeError, UnicodeError) as error:
            print(error, file=sys.stderr)
            return 1
        if artifacts or args.comparison != "bytes":
            reference_frames = settled(reference, args.comparison, reference_artifacts)
            candidate_frames = settled(candidate, args.comparison, candidate_artifacts)
            if args.comparison != "bytes":
                if args.suite == "run":
                    print(
                        "Settled run comparison normalizes the final summary's elapsed time."
                    )
                return compare(reference_frames, candidate_frames, args.comparison)
    return compare(reference, candidate, "bytes", settled_matches)


if __name__ == "__main__":
    raise SystemExit(main())
