"""Exercise the Python and Rust editors with synthetic input in headless PTYs."""

from __future__ import annotations

import argparse
import base64
import errno
import os
import re
import selectors
import shutil
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

from check_rust_tui import ROOT, Step, Terminal, environment, open_terminal

COPY = b"\x03"
CUT = b"\x18"
UNDO = b"\x1a"
SELECT_DOCUMENT = b"\x1b[18~"
SELECT_LINE = b"\x1b[17~"
SELECT_WORD_RIGHT = b"\x1b[1;6C"
SHIFT_END = b"\x1b[1;2F"
SHIFT_HOME = b"\x1b[1;2H"
END = b"\x1b[F"
DOWN = b"\x1b[B"
PAGE_UP = b"\x1b[5~"
PAGE_DOWN = b"\x1b[6~"
OSC52 = re.compile(rb"\x1b\]52;c;([A-Za-z0-9+/=]*)\x07")
DRAFT = "Café界 alpha,beta\nSecond line."
WIDE = "Café界"
WRAPPED = "x" * 93 + WIDE + " alpha"
LONG_DRAFT = "\n".join(f"Sample line {number:02d}." for number in range(1, 40))


def mouse(x: int, y: int, button: int = 0, pressed: bool = True) -> bytes:
    return f"\x1b[<{button};{x + 1};{y + 1}{'M' if pressed else 'm'}".encode()


def click(x: int, y: int, *, shift: bool = False) -> bytes:
    button = 4 if shift else 0
    return mouse(x, y, button) + mouse(x, y, button, False)


def drag(x: int, y: int, to_x: int, to_y: int) -> bytes:
    return mouse(x, y) + mouse(to_x, to_y, 32) + mouse(to_x, to_y, 0, False)


def paste(text: str) -> bytes:
    return b"\x1b[200~" + text.encode() + b"\x1b[201~"


@dataclass(frozen=True)
class Scenario:
    name: str
    steps: tuple[bytes, ...]
    clipboard: tuple[str, ...]
    prompt: bool = False


SCENARIOS = (
    Scenario(
        "click within Unicode draft",
        (paste(DRAFT), click(18, 3), b"!", SELECT_DOCUMENT + COPY),
        ("Café界! alpha,beta\nSecond line.",),
    ),
    Scenario(
        "shift-click starts a fresh selection",
        (
            paste(DRAFT),
            click(12, 3),
            click(18, 3, shift=True),
            b"!",
            SELECT_DOCUMENT + COPY,
        ),
        ("Café界! alpha,beta\nSecond line.",),
    ),
    Scenario(
        "drag across Unicode, copy, cut, and undo",
        (
            paste(DRAFT),
            drag(12, 3, 18, 3),
            COPY,
            CUT,
            UNDO,
            COPY,
            SELECT_DOCUMENT + COPY,
        ),
        (WIDE, WIDE, WIDE, DRAFT),
    ),
    Scenario(
        "punctuation-aware draft word selection",
        (
            paste(DRAFT),
            click(19, 3),
            SELECT_WORD_RIGHT + COPY,
            SELECT_WORD_RIGHT + COPY,
        ),
        ("alpha", "alpha,"),
    ),
    Scenario(
        "combining marks are boundaries in Unicode word selection",
        (
            paste("a\u05b0b suffix"),
            click(12, 3),
            SELECT_WORD_RIGHT + COPY,
            SELECT_WORD_RIGHT + COPY,
        ),
        ("a", "a\u05b0"),
    ),
    Scenario(
        "wrapped drag and logical line selection",
        (paste(WRAPPED), drag(12, 4, 18, 4), COPY, SELECT_LINE + COPY),
        (WIDE, WRAPPED),
    ),
    Scenario(
        "wrapped end stays on its visual row",
        (paste(WRAPPED), click(12, 3), END, b"!", SELECT_DOCUMENT + COPY),
        ("x" * 92 + "!x" + WIDE + " alpha",),
    ),
    Scenario(
        "down remembers the column across a short middle row",
        (
            paste("abcdefgh\nx\nABCDEFGH"),
            click(18, 3),
            DOWN,
            DOWN,
            b"!",
            SELECT_DOCUMENT + COPY,
        ),
        ("abcdefgh\nx\nABCDEF!GH",),
    ),
    Scenario(
        "cut a complete line and retain the cursor column",
        (
            paste("Alpha first\nSecond line"),
            click(16, 3),
            CUT,
            b"!",
            SELECT_DOCUMENT + COPY,
        ),
        ("Alpha first\n", "Seco!nd line"),
    ),
    Scenario(
        "page keys move the cursor inside a scrolled draft",
        (
            paste(LONG_DRAFT),
            mouse(49, 5, 64),
            PAGE_UP,
            b"!",
            PAGE_DOWN,
            b"?",
            SELECT_DOCUMENT + COPY,
        ),
        (LONG_DRAFT.replace("Sample line 24.", "Sample line 24.!") + "?",),
    ),
    Scenario(
        "modal drag, cut, and first-line paste",
        (
            paste("Café界 alpha,beta\nDiscarded suffix"),
            drag(21, 19, 27, 19),
            COPY,
            CUT,
            SHIFT_END + COPY,
        ),
        (WIDE, WIDE, " alpha,beta"),
        prompt=True,
    ),
    Scenario(
        "modal shift-click",
        (
            paste("Café界 alpha,beta"),
            click(21, 19),
            click(27, 19, shift=True),
            b"!",
            END + SHIFT_HOME + COPY,
        ),
        ("Café界! alpha,beta",),
        prompt=True,
    ),
    Scenario(
        "modal refocus selects the input after the help pane",
        (paste("Café界 alpha,beta"), b"\t", b"\t", b"\t", b"\t", COPY),
        ("Café界 alpha,beta",),
        prompt=True,
    ),
)


def drain(terminal: Terminal, keys: bytes) -> bytes:
    terminal.master.write(keys)
    result = bytearray()
    deadline = time.monotonic() + 1
    with selectors.DefaultSelector() as selector:
        selector.register(terminal.master, selectors.EVENT_READ)
        while time.monotonic() < deadline and selector.select(0.12):
            try:
                chunk = os.read(terminal.master.fileno(), 65536)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
                chunk = b""
            if not chunk:
                raise RuntimeError("editor exited before the scenario finished")
            result.extend(chunk)
    return bytes(result)


def exercise(command: list[str], work: Path, scenario: Scenario) -> tuple[str, ...]:
    work.mkdir()
    # A bare PTY only records OSC 52 bytes. No terminal emulator or system
    # clipboard receives those messages.
    with open_terminal(command, work, environment(work), (40, 120)) as terminal:
        terminal.step(Step("editor startup", marker=b"Text to edit", quiet=0.12))
        if scenario.prompt:
            terminal.step(
                Step(
                    "open file prompt", b"\x0f", marker=b"Open a text file", quiet=0.12
                )
            )
        raw = b"".join(drain(terminal, keys) for keys in scenario.steps)
        return tuple(base64.b64decode(value).decode() for value in OSC52.findall(raw))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--python", type=Path, default=Path(sys.executable))
    parser.add_argument("--reference-project", type=Path, default=ROOT)
    args = parser.parse_args()
    binary = args.binary.resolve()
    if not binary.is_file():
        parser.error(f"missing executable {binary}")
    failed = False
    with tempfile.TemporaryDirectory(prefix="deslop-editor-") as scratch:
        work = Path(scratch)
        source = work / "reference" / "src"
        shutil.copytree(
            args.reference_project / "src",
            source,
            ignore=shutil.ignore_patterns("__pycache__"),
        )
        candidate = work / "candidate" / binary.name
        candidate.parent.mkdir()
        shutil.copy2(binary, candidate)
        original = [
            str(args.python.absolute()),
            "-EsB",
            str(source / "deslop.py"),
            "--here",
        ]
        port = [str(candidate), "--here"]
        for index, scenario in enumerate(SCENARIOS):
            try:
                python = exercise(original, work / f"python-{index}", scenario)
                rust = exercise(port, work / f"rust-{index}", scenario)
            except (OSError, RuntimeError) as error:
                print(f"FAIL {scenario.name}: {error}")
                failed = True
                continue
            if python != scenario.clipboard or rust != scenario.clipboard:
                print(
                    f"FAIL {scenario.name}: expected {scenario.clipboard!r}, Python {python!r}, Rust {rust!r}"
                )
                failed = True
            else:
                print(f"PASS {scenario.name}: {len(rust)} exact clipboard payloads")
    if not failed:
        count = sum(len(case.clipboard) for case in SCENARIOS)
        print(
            f"{len(SCENARIOS)} editor scenarios and {count} ordered clipboard payloads matched."
        )
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
