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

ROOT = Path(__file__).resolve().parents[1]
TIMEOUT = 12.0
QUIET = 0.45
CSI = re.compile(rb"\x1b\[[0-?]*[ -/]*[@-~]")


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
):
    master_fd, slave_fd = pty.openpty()
    with os.fdopen(master_fd, "r+b", buffering=0) as master:
        try:
            termios.tcsetwinsize(slave_fd, size)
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
    Step("automatic run result", marker=b"This is the full edited document."),
    Step("open save result", b"w", marker=b"deslopified.txt"),
    Step("save result", b"\r", marker=b"Saved to deslopified.txt"),
    Step("reopen save result", b"w", marker=b"deslopified.txt"),
    Step("ask before overwriting", b"\r", marker=b"Choose another name"),
    Step("cancel overwrite", b"\x1b"),
    Step("request save again", b"w", marker=b"deslopified.txt"),
    Step("show replace choices", b"\r", marker=b"Choose another name"),
    Step("select replace", b"\x1b[B", marker=b"Replace this file"),
    Step("overwrite after confirmation", b"\r"),
    Step("reuse result", b"u", marker=b"The study included 24 participants."),
    Step("leave after run", b"\x11", exits=True),
)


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
                        Step(name, keys, quiet=0.18),
                        artifacts / filename if artifacts else None,
                    )
        for height, width in ((9, 17), (24, 80), (32, 42)):
            with open_terminal(commands[0], cwd, env, (height, width)) as terminal:
                name = f"setup {width}x{height} initial"
                filename = name.replace(" ", "-") + ".ansi"
                checkpoints[name] = terminal.step(
                    Step(name, quiet=0.18),
                    artifacts / filename if artifacts else None,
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


def compare(reference: dict[str, bytes], candidate: dict[str, bytes]) -> int:
    mismatches = 0
    for name, expected in reference.items():
        actual = candidate[name]
        if actual == expected:
            print(f"MATCH {name} ({len(actual)} bytes)")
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
    print(f"{len(reference) - mismatches}/{len(reference)} checkpoints match")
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
        help="write reference and candidate ANSI bytes in this directory",
    )
    args = parser.parse_args()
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
        except (OSError, RuntimeError) as error:
            print(error, file=sys.stderr)
            return 1
    return compare(reference, candidate)


if __name__ == "__main__":
    raise SystemExit(main())
