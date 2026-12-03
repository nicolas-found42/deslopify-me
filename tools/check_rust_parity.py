"""Compare installed Rust commands with a standalone Python reference, offline."""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Callable, Iterable
from contextlib import ExitStack
from dataclasses import dataclass, field, replace
from pathlib import Path

from check_rust_edit import KEY, Scenario, serve
from install import COMMANDS, ROOT


@dataclass(frozen=True)
class Case:
    command: str
    name: str
    args: tuple[str, ...] = ()
    status: int | None = 0
    files: dict[str, bytes] = field(default_factory=dict)
    stdin: bytes = b""
    columns: str = "80"
    symlinks: dict[str, str] = field(default_factory=dict)
    environment: dict[str, str] = field(default_factory=dict)
    closed_stdout: bool = False


@dataclass(frozen=True)
class Receipt:
    status: int
    stdout: bytes
    stderr: bytes
    files: dict[str, bytes | None]
    symlinks: dict[str, str]


def jsonl(rows: Iterable[dict]) -> bytes:
    return "".join(json.dumps(row) + "\n" for row in rows).encode("utf-8")


def supports_raw_paths() -> bool:
    with tempfile.TemporaryDirectory(prefix="deslop-byte-name-") as scratch:
        sample = Path(scratch) / os.fsdecode(b"sample\xff.txt")
        try:
            sample.touch()
        except OSError:
            # macOS filesystems can reject otherwise legal POSIX byte names.
            return False
        return True


def checks(reference_project: Path) -> Iterable[Case]:
    for command in COMMANDS:
        yield Case(command, "help", ("--help",))
        yield Case(
            command, "help with a closed pipe", ("--help",), 120, closed_stdout=True
        )
        yield Case(command, "help at narrower width", ("--help",), columns="56")
        yield Case(command, "help at very narrow width", ("--help",), columns="20")
        yield Case(command, "help at wide width", ("--help",), columns="140")
        yield Case(command, "help with Unicode width", ("--help",), columns="４０")
        yield Case(command, "help with padded width", ("--help",), columns=" 40 ")
        yield Case(command, "invalid arguments", ("--unknown-option",), 2)

    sample = b"The sample had 24 participants.\n"
    original = {"original.txt": sample}
    offline = ("--check-against", "original.txt")
    yield Case(
        "deslop",
        "offline report with a closed pipe",
        offline,
        120,
        files=original,
        stdin=sample,
        closed_stdout=True,
    )
    yield Case(
        "deslop",
        "unchanged file",
        (*offline, "same.txt"),
        files={
            **original,
            "same.txt": sample,
        },
    )
    yield Case(
        "deslop",
        "newline translation",
        offline,
        files=original,
        stdin=sample.replace(b"\n", b"\r\n"),
    )
    yield Case(
        "deslop",
        "edited stdin",
        offline,
        files=original,
        stdin=b"There were 24 participants in the sample.\n",
    )
    yield Case(
        "deslop",
        "explicit empty candidate path reads stdin",
        (*offline, ""),
        files=original,
        stdin=sample,
    )
    yield Case(
        "deslop",
        "non-ASCII path with parent relative to a directory symlink",
        ("--check-against", "linked directory/../résumé.txt", "./linked file.txt"),
        files={"documents/résumé.txt": sample, "documents/subdirectory/keep": b""},
        symlinks={
            "linked directory": "documents/subdirectory",
            "linked file.txt": "documents/résumé.txt",
        },
    )
    yield Case(
        "deslop",
        "file path with trailing slash and dot",
        (*offline, "original.txt/."),
        files=original,
    )
    yield Case("deslop", "short help with following characters", ("-hx",), None)
    yield Case("deslop", "Unicode integer before help", ("--k", "๑๐", "--help"))
    yield Case(
        "deslop",
        "integer wider than 64 bits before help",
        ("--k", "123456789012345678901234567890", "--help"),
    )
    yield Case(
        "deslop",
        "changed number",
        (*offline, "changed.txt"),
        1,
        {
            **original,
            "changed.txt": sample.replace(b"24", b"42"),
        },
    )
    yield Case(
        "deslop",
        "reordered quantities",
        (*offline, "-", "--profile", "academic"),
        1,
        {"original.txt": b"Revenue was $10. Profit was $2.\n"},
        b"Revenue was $2. Profit was $10.\n",
    )
    yield Case(
        "deslop",
        "changed protected Markdown",
        offline,
        1,
        {
            "original.txt": "# Results\n\n> José used `measure()`.\n\nRate: 2.5% [1].\n".encode(),
        },
        "# Results\n\n> José used `sample()`.\n\nRate: 2.5% [2].\n".encode(),
    )
    yield Case("deslop", "missing candidate", (*offline, "absent.txt"), 2, original)
    yield Case(
        "deslop",
        "invalid UTF-8 file",
        (*offline, "binary.bin"),
        2,
        {
            **original,
            "binary.bin": b"\xff",
        },
    )
    raw_path = os.fsdecode(b"raw\xff.txt")
    raw_choice = os.fsdecode(b"unknown\xff")
    pua_path = "literal-\ue0ff\U000f0080.txt"
    yield Case("deslop", "raw argv invalid choice", ("--profile", raw_choice), 2)
    yield Case("deslop", "raw argv unknown option", (f"--{raw_choice}",), 2)
    yield Case("deslop", "raw argv missing path", (raw_path,), 2)
    yield Case(
        "deslop", "raw argv missing check path", (*offline, raw_path), 2, original
    )
    yield Case(
        "deslop-observe", "raw argv missing observed path", ("report", raw_path), 2
    )
    yield Case(
        "deslop",
        "genuine PUA filename",
        (*offline, pua_path),
        files={**original, pua_path: sample},
    )
    if supports_raw_paths():
        yield Case(
            "deslop",
            "existing raw-byte filename",
            ("--check-against", raw_path, pua_path),
            files={raw_path: sample, pua_path: sample},
        )
        raw_folder = os.fsdecode(b"run\xff")
        yield Case(
            "deslop-observe",
            "existing raw-byte run folder",
            ("report", raw_folder, "--json"),
            files={f"{raw_folder}/events.jsonl": b""},
        )
    yield Case(
        "deslop",
        "surrogateescape stdin ordinary prose",
        (*offline, "-"),
        files=original,
        stdin=b"The sample had 24 parti\xffcipants.\n",
    )
    yield Case(
        "deslop",
        "surrogateescape stdin in protected code with genuine PUA",
        (*offline, ""),
        1,
        {"original.txt": "The value is `f(\ue0ff\U000f0080)`.\n".encode()},
        b"The value is `f(\xff\xed\xa0\x80)`.\n",
    )
    yield Case(
        "deslop",
        "literal surrogate transport characters in stdin",
        (*offline, "-"),
        files={"original.txt": "The value is `f(\uffff\ue0ff\U000f0080)`.\n".encode()},
        stdin="The value is `f(\uffff\ue0ff\U000f0080)`.\n".encode(),
    )
    yield Case(
        "deslop",
        "installed stdin ignores a strict Python environment override",
        (*offline, "-"),
        0,
        original,
        b"The sample had 24 parti\xffcipants.\n",
        environment={"PYTHONIOENCODING": "utf-8:strict"},
    )
    yield Case(
        "deslop",
        "surrogateescape stdin reaches credential validation",
        ("-",),
        2,
        stdin=b"\xff\n",
    )
    yield Case(
        "deslop",
        "named UTF-8 files normalize CRLF and bare CR",
        (*offline, "windows.txt"),
        files={
            "original.txt": sample + b"\n",
            "windows.txt": sample.replace(b"\n", b"\r\n") + b"\r",
        },
    )
    yield Case("deslop", "missing input", ("missing.txt",), 2)
    yield Case("deslop", "empty input", status=2, stdin=b" \t\n")
    yield Case("deslop", "TUI needs a terminal", ("--tui", "--here"), 2)
    yield Case("deslop", "invalid duration", ("--time-limit", "later"), 2, stdin=sample)
    yield Case(
        "deslop",
        "duration with control whitespace",
        ("--time-limit", "\x1d1s"),
        2,
        stdin=sample,
    )
    yield Case(
        "deslop",
        "blank audience with control whitespace",
        ("--audience", "\x1d"),
        2,
        stdin=sample,
    )
    yield Case(
        "deslop",
        "large positive limit during validation",
        ("--k", "18446744073709551699"),
        2,
        stdin=sample,
    )
    for name, content in (
        ("invalid start", b"note\xff"),
        ("invalid continuation", b"note\xe1\x80\xff"),
        ("incomplete sequence", b"note\xf0\x90\x80"),
    ):
        yield Case(
            "deslop",
            f"system prompt with {name}",
            ("--system-file", "prompt"),
            2,
            {"prompt": content},
            sample,
        )
    yield Case(
        "deslop",
        "invalid settings",
        ("--k", "0", "--threshold", "0.4"),
        2,
        stdin=sample,
    )
    yield Case(
        "deslop",
        "occupied run directory",
        ("--out-dir", "prior run"),
        2,
        {
            "prior run/input.txt": b"An earlier run.\n",
        },
        sample,
    )

    events = jsonl(
        [
            {"kind": "run_start", "t": 10.0, "writers": ["test:writer"], "words": 5},
            {
                "kind": "round",
                "t": 11.0,
                "iteration": 0,
                "best_failing": {"u1": ["voice"]},
            },
            {
                "kind": "try",
                "t": 11.2,
                "model": "test:writer",
                "outcome": "writer_transient",
                "writer_error": {"error": "RateLimitError", "status": 429},
            },
            {
                "kind": "try",
                "t": 11.8,
                "model": "test:writer",
                "outcome": "scored",
                "targets": ["voice"],
                "fixed": ["voice"],
                "stages": {"writer": 0.4},
            },
            {"kind": "round", "t": 12.0, "iteration": 1, "best_failing": {"u1": []}},
            {
                "kind": "run_end",
                "t": 12.5,
                "outcome": "PASS",
                "outcome_code": "PASS",
                "success": True,
                "cost_jev": 0.001,
                "cost_gen": 0.002,
            },
        ]
    )
    run = {"prior run/events.jsonl": events + b'{"kind": "partial'}
    yield Case("deslop-observe", "report help", ("report", "--help"))
    yield Case("deslop-observe", "watch help", ("watch", "--help"))
    yield Case("deslop-observe", "missing report path", ("report", "absent"), 2)
    yield Case(
        "deslop-observe",
        "watch rejects an event file",
        ("watch", "prior run/events.jsonl"),
        2,
        run,
    )
    yield Case(
        "deslop-observe", "saved run JSON", ("report", "prior run", "--json"), files=run
    )
    yield Case("deslop-observe", "saved run text", ("report", "prior run"), files=run)
    yield Case(
        "deslop-observe",
        "saved run with arbitrary-size integer counts",
        ("report", "prior run", "--json"),
        files={
            "prior run/events.jsonl": jsonl(
                [
                    {
                        "kind": "run_start",
                        "t": 10.0,
                        "k": 10**350 + 123,
                        "patience": 10**48 + 456,
                    },
                ]
            )
        },
    )
    yield Case(
        "deslop-observe",
        "older run with quoted count fields",
        ("report", "prior run", "--json"),
        files={
            "prior run/events.jsonl": jsonl(
                [
                    {
                        "kind": "run_start",
                        "t": 10.0,
                        "k": str(10**350 + 123),
                        "patience": "\0deslop-count:100000000000000000001",
                    },
                ]
            )
        },
    )
    yield Case(
        "deslop-observe",
        "event file JSON",
        ("report", "prior run/events.jsonl", "--json"),
        files=run,
    )
    yield Case(
        "deslop-observe",
        "benchmark report JSON",
        ("report", "bench", "--json"),
        files={
            "bench/first/events.jsonl": events,
            "bench/second/events.jsonl": jsonl(
                [
                    {"kind": "round", "iteration": 1, "t": 20.0},
                    {
                        "kind": "log",
                        "msg": "try 1 test:writer needs semantic review",
                        "t": 20.3,
                    },
                ]
            ),
            "bench/second/report.md": b"Previous report\n",
            "bench/results.json": json.dumps(
                {
                    "rows": [
                        {
                            "id": "second",
                            "outcome": "FAIL",
                            "outcome_code": "FAIL",
                            "success": False,
                        },
                    ]
                }
            ).encode("utf-8"),
        },
    )

    yield Case("deslop-bench", "invalid corpus", ("--set", "missing"), 2)
    yield Case("deslop-bench", "invalid parallelism", ("--parallel", "many"), 2)

    for subcommand in ("prepare", "freeze", "plan", "template", "compare-framing"):
        yield Case("deslop-calibrate", f"{subcommand} help", (subcommand, "--help"))
    yield Case("deslop-calibrate", "plan text", ("plan",))
    yield Case(
        "deslop-calibrate",
        "plan JSON",
        (
            "plan",
            "--json",
            "--parameters",
            "56",
            "--target-pass",
            ".85",
            "--confidence",
            ".90",
        ),
    )
    yield Case(
        "deslop-calibrate",
        "case template",
        ("template", "--out", "trial/cases.jsonl", "--per-genre", "5"),
    )
    yield Case(
        "deslop-calibrate",
        "diagnostic report",
        (
            "diagnostic.jsonl",
            "--out",
            "trial/report.json",
            "--diagnostic",
            "--max-false-accept",
            "0.05",
            "--max-false-reject",
            "0.10",
        ),
        files={
            "diagnostic.jsonl": (
                reference_project / "tests/fixtures/calibration-diagnostic.jsonl"
            ).read_bytes(),
        },
    )

    yield Case("deslop-make-battery", "default output")
    yield Case(
        "deslop-make-battery",
        "explicit output",
        ("--out", "custom battery.json"),
        files={"custom battery.json": b"old contents\n"},
    )

    scores = jsonl(
        {
            "key": f"{kind}:{index:016x}",
            "kind": kind,
            "group": "sample",
            "pair": str(index),
            "scores": {"voice": score, "stock": score * 0.5},
        }
        for index in range(10)
        for kind, score in [
            ("human", 0.5 + index / 30),
            ("ai", 0.1 + index / 20),
            ("edited", 0.2 + index / 20),
        ]
    )
    yield Case("deslop-corpus-floors", "score help", ("score", "--help"))
    yield Case("deslop-corpus-floors", "floors help", ("floors", "--help"))
    yield Case(
        "deslop-corpus-floors",
        "derive floors",
        ("floors", "--scores", "scores.jsonl"),
        files={"scores.jsonl": scores},
    )


Launcher = Callable[[Case], list[str | Path]]


def checkout_stdio_checks(cases: list[Case], commands: Iterable[str]) -> Iterable[Case]:
    for command in commands:
        for codec in ("utf-8-sig", "utf-16", "utf-32be", "utf-7", "ascii"):
            env = {"PYTHONIOENCODING": codec}
            yield Case(command, f"checkout {codec} help", ("--help",), environment=env)
            yield Case(
                command,
                f"checkout {codec} argument error",
                ("--défaut",),
                2,
                environment=env,
            )
    if "deslop" in commands:
        text = "参加者は24人です。\n"
        options = ("--check-against", "original.txt", "-")
        for codec in ("iso2022_jp", "utf-8-sig", "utf-16", "utf-32be"):
            yield Case(
                "deslop",
                f"checkout {codec} stdin",
                options,
                files={"original.txt": text.encode()},
                stdin=text.encode(codec),
                environment={"PYTHONIOENCODING": codec},
            )
        for codec, payload, decoded in (
            ("cp1252", b"The fee was \x8010.\n", "The fee was €10.\n"),
            ("utf-8:replace", b"A\xff B\n", "A� B\n"),
            ("utf-8:ignore", b"A\xff B\n", "A B\n"),
            ("utf-8:backslashreplace", b"A\xff B\n", "A\\xff B\n"),
            ("ascii:replace", b"A\xc3\xa9 B\n", "A�� B\n"),
            ("ascii:surrogateescape", b"A\xc3\xa9 B\n", "Aé B\n"),
        ):
            yield Case(
                "deslop",
                f"checkout {codec} stdin",
                options,
                None,
                files={"original.txt": decoded.encode()},
                stdin=payload,
                environment={"PYTHONIOENCODING": codec},
            )
        yield Case(
            "deslop",
            "checkout strict ASCII rejects valid UTF-8 stdin",
            options,
            2,
            files={"original.txt": "Aé B\n".encode()},
            stdin="Aé B\n".encode(),
            environment={"PYTHONIOENCODING": "ascii"},
        )
        yield Case(
            "deslop",
            "checkout ISO-2022-JP stderr switches charsets for escaped characters",
            ("--日本😋語",),
            2,
            environment={"PYTHONIOENCODING": "iso2022_jp"},
        )
        utf7_text = "参加者😋! café+ ~\\ 24人です。\n"
        yield Case(
            "deslop",
            "checkout UTF-7 stdin with punctuation and a supplementary character",
            options,
            files={"original.txt": utf7_text.encode()},
            stdin=utf7_text.encode("utf-7"),
            environment={"PYTHONIOENCODING": "utf-7"},
        )
        yield Case(
            "deslop",
            "checkout UTF-7 stderr preserves a POSIX argument byte",
            (os.fsdecode(b"--invalid-\xff"),),
            2,
            environment={"PYTHONIOENCODING": "utf-7"},
        )
        protected = "The marker is `\uffff\ue100\ue500\uffff\ue0ff`.\n"
        for name, candidate, status in (
            ("literal private-use tags", protected, 0),
            ("distinct surrogate units", "The marker is `\ud800x\udc00\udcff`.\n", 1),
        ):
            yield Case(
                "deslop",
                f"checkout UTF-7 offline comparison with {name}",
                options,
                status,
                files={"original.txt": protected.encode()},
                stdin=candidate.encode("utf-7"),
                environment={"PYTHONIOENCODING": "utf-7"},
            )
    if "deslop-corpus-floors" in commands:
        floors = next(case for case in cases if case.name == "derive floors")
        yield replace(
            floors,
            name="checkout utf-8-sig across incremental stdout",
            args=(*floors.args, "--out", "proxy_floors.json"),
            environment={"PYTHONIOENCODING": "utf-8-sig"},
        )


def run(
    launch: Launcher, case: Case, work: Path, *, checkout: Path | None = None
) -> Receipt:
    work.mkdir()
    for name, data in case.files.items():
        path = work / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    for name, target in case.symlinks.items():
        path = work / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.symlink_to(target)
    # Keep OS and emulator home caches outside the run's artifact directory.
    home = Path(tempfile.mkdtemp(prefix="deslop-home-", dir=work.parent))
    env = {
        "PATH": os.defpath,
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(work / "config"),
        "DESLOP_NO_GHOSTTY": "1",
        "LC_ALL": "C",
        "TZ": "UTC",
        "TERM": "dumb",
        "NO_COLOR": "1",
        "COLUMNS": case.columns,
        **case.environment,
    }
    try:
        with ExitStack() as streams:
            output = subprocess.PIPE
            if case.closed_stdout:
                reader, writer = os.pipe()
                os.close(reader)
                output = streams.enter_context(os.fdopen(writer, "wb"))
            args = [*launch(case), *case.args]
            executable = None
            if checkout:
                executable = args[0]
                args[0] = checkout / COMMANDS[case.command]
            process = subprocess.run(
                args,
                executable=executable,
                cwd=work,
                env=env,
                stdout=output,
                stderr=subprocess.PIPE,
                input=case.stdin,
                timeout=30,
            )
        paths = list(work.rglob("*"))
        files = {
            path.relative_to(work).as_posix()
            + ("/" if path.is_dir() else ""): path.read_bytes()
            if path.is_file()
            else None
            for path in paths
            if not path.is_symlink()
        }
        symlinks = {
            path.relative_to(work).as_posix(): os.readlink(path)
            for path in paths
            if path.is_symlink()
        }
        return Receipt(
            process.returncode, process.stdout or b"", process.stderr, files, symlinks
        )
    finally:
        shutil.rmtree(work)
        shutil.rmtree(home)


def byte_difference(field_name: str, reference: bytes, candidate: bytes) -> str:
    offset = next(
        (index for index, (a, b) in enumerate(zip(reference, candidate)) if a != b),
        min(len(reference), len(candidate)),
    )
    start = max(offset - 24, 0)
    end = offset + 72
    return (
        f"{field_name} differs at byte {offset}\n"
        f"    Python ({len(reference)} bytes): {reference[start:end]!r}\n"
        f"    Rust   ({len(candidate)} bytes): {candidate[start:end]!r}"
    )


def differences(reference: Receipt, candidate: Receipt) -> Iterable[str]:
    if reference.status != candidate.status:
        yield f"exit status differs: Python {reference.status}, Rust {candidate.status}"
    for field_name in ("stdout", "stderr"):
        old, new = getattr(reference, field_name), getattr(candidate, field_name)
        if old != new:
            yield byte_difference(field_name, old, new)
    for path in sorted(reference.symlinks.keys() | candidate.symlinks.keys()):
        old_target, new_target = (
            reference.symlinks.get(path),
            candidate.symlinks.get(path),
        )
        if old_target != new_target:
            yield f"symlink {path} target differs: Python {old_target!r}, Rust {new_target!r}"
    for path in sorted(reference.files.keys() - candidate.files.keys()):
        yield f"Rust is missing {path}"
    for path in sorted(candidate.files.keys() - reference.files.keys()):
        yield f"Rust added {path}"
    for path in sorted(reference.files.keys() & candidate.files.keys()):
        old, new = reference.files[path], candidate.files[path]
        if old != new:
            if old is None or new is None:
                yield f"file type differs: {path}"
            else:
                yield byte_difference(path, old, new)


def compare(
    cases: list[Case],
    reference: Launcher,
    candidate: Launcher,
    work: Path,
    *,
    checkout: Path | None = None,
) -> int:
    failures = 0
    for case in cases:
        label = f"{case.command} / {case.name}"
        try:
            expected = run(reference, case, work)
            if case.status is not None and expected.status != case.status:
                raise ValueError(
                    f"reference exited {expected.status}, expected {case.status}: {expected.stderr!r}"
                )
            actual = run(candidate, case, work, checkout=checkout)
            mismatches = list(differences(expected, actual))
        except (OSError, ValueError, subprocess.TimeoutExpired) as error:
            mismatches = [str(error)]
        if mismatches:
            failures += 1
            print(f"FAIL {label}\n  " + "\n  ".join(mismatches))
        else:
            print(f"PASS {label}")
    print(f"{len(cases) - failures}/{len(cases)} offline cases matched byte for byte.")
    return int(failures > 0)


def compare_unencodable_input(
    reference: Launcher,
    candidate: Launcher,
    work: Path,
    *,
    checkout: Path | None = None,
) -> int:
    options = ("-", "--out-dir", "run")
    existing = {"run/report.md": b"Existing run.\n"}
    empty_input = {"run/": None, "run/input.txt": b""}
    occupied = {"run/": None, **existing}
    one = b"UnicodeEncodeError: 'utf-8' codec can't encode character '\\udcff' in position 0: surrogates not allowed\n"
    several = b"UnicodeEncodeError: 'utf-8' codec can't encode characters in position 5-7: surrogates not allowed\n"
    invocations = (
        (Case("deslop", "one surrogate", options, 1, stdin=b"\xff"), empty_input, one),
        (
            Case(
                "deslop",
                "one surrogate with colored traceback",
                options,
                1,
                stdin=b"\xff",
                environment={"FORCE_COLOR": "1", "NO_COLOR": ""},
            ),
            empty_input,
            None,
        ),
        (
            Case(
                "deslop",
                "surrogate sequence",
                options,
                1,
                stdin=b"alpha\xed\xa0\x80omega",
            ),
            empty_input,
            several,
        ),
        (
            Case(
                "deslop",
                "invalid policy before occupied directory",
                (*options, "--battery", "missing-policy.json"),
                2,
                existing,
                b"\xff",
            ),
            occupied,
            b"Invalid acceptance policy: [Errno 2] No such file or directory: 'missing-policy.json'\n",
        ),
        (
            Case(
                "deslop",
                "directory collision before encoding",
                options,
                2,
                existing,
                b"\xff",
            ),
            occupied,
            b"The folder run already has run files. Use --out-dir with a different folder to keep the earlier run.\n",
        ),
    )
    if checkout is not None:
        invocations = tuple(
            (
                Case(
                    "deslop",
                    name,
                    options,
                    1,
                    stdin=source,
                    environment={"PYTHONIOENCODING": "utf-7"},
                ),
                empty_input,
                line.encode("utf-7"),
            )
            for name, source, line in (
                (
                    "UTF-7 high surrogate",
                    b"+2AA-",
                    "UnicodeEncodeError: 'utf-8' codec can't encode character '\\ud800' in position 0: surrogates not allowed\n",
                ),
                (
                    "UTF-7 low surrogate after literal private-use tags",
                    "X\uffff\ue100\udc01".encode("utf-7"),
                    "UnicodeEncodeError: 'utf-8' codec can't encode character '\\udc01' in position 3: surrogates not allowed\n",
                ),
                (
                    "UTF-7 consecutive isolated code units",
                    "😀".encode("utf-7") + b"+2AA-+3AA-",
                    "UnicodeEncodeError: 'utf-8' codec can't encode characters in position 1-2: surrogates not allowed\n",
                ),
            )
        )
        invocations += (
            (
                Case(
                    "deslop",
                    "UTF-7 surrogate with colored traceback",
                    options,
                    1,
                    stdin=b"+2AA-",
                    environment={"PYTHONIOENCODING": "utf-7", "PYTHON_COLORS": "1"},
                ),
                empty_input,
                None,
            ),
        )
    failures = 0
    with serve(Scenario("unencodable-stdin", "", "")) as (base, fixture):
        environment = {
            "OPENROUTER_API_KEY": KEY,
            "HTTP_PROXY": base,
            "HTTPS_PROXY": base,
            "ALL_PROXY": base,
            "NO_PROXY": "127.0.0.1,localhost",
        }
        for case, files, line in invocations:
            fixture.reset()
            case = replace(case, environment={**environment, **case.environment})
            try:
                expected = run(reference, case, work)
                actual = run(candidate, case, work, checkout=checkout)
                if case.status == 1:
                    if not expected.stderr.startswith(
                        b"Traceback (most recent call last):\n"
                    ):
                        raise ValueError(
                            "Python did not report the expected encoding traceback"
                        )
                    if line is not None and not expected.stderr.endswith(line):
                        raise ValueError("Python did not report the expected exception")
                elif expected.stderr != line:
                    raise ValueError("Python did not report the expected startup error")
                if (
                    expected.status != case.status
                    or expected.stdout
                    or expected.files != files
                    or expected.symlinks
                ):
                    raise ValueError(f"unexpected Python receipt: {expected!r}")
                mismatches = list(differences(expected, actual))
                if fixture.exchanges or fixture.errors:
                    mismatches.append(
                        f"unexpected provider traffic: {fixture.exchanges!r}, {fixture.errors!r}"
                    )
            except (OSError, ValueError, subprocess.TimeoutExpired) as error:
                mismatches = [str(error)]
            if mismatches:
                failures += 1
                print(f"FAIL deslop / {case.name}\n  " + "\n  ".join(mismatches))
            else:
                print(
                    f"PASS deslop / {case.name} (exact output and artifacts, zero provider calls)"
                )
    print(
        f"{len(invocations) - failures}/{len(invocations)} malformed-input allocation cases matched byte for byte."
    )
    return int(failures > 0)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "rust_bin_dir", type=Path, help="directory with the Rust executables"
    )
    parser.add_argument(
        "--reference-project",
        type=Path,
        default=ROOT,
        help="checkout containing the original src/ and synthetic test fixture",
    )
    parser.add_argument(
        "--reference-python",
        type=Path,
        default=Path(sys.executable),
        help="Python interpreter with the reference dependencies installed",
    )
    parser.add_argument(
        "--command",
        action="append",
        choices=tuple(COMMANDS),
        help="test this command only (repeatable, default: all six)",
    )
    args = parser.parse_args()
    binary_dir = args.rust_bin_dir.resolve()
    commands = args.command or COMMANDS
    for command in commands:
        binary = binary_dir / command
        if not binary.is_file() or not os.access(binary, os.X_OK):
            parser.error(f"missing executable {binary}")

    with tempfile.TemporaryDirectory(prefix="deslop parity ") as folder:
        root = Path(folder).resolve()
        source = root / "reference café" / "src"
        shutil.copytree(
            args.reference_project / "src",
            source,
            ignore=shutil.ignore_patterns("__pycache__"),
        )

        def reference(case: Case) -> list[str | Path]:
            # Preserve the virtual environment path and the legacy script basename.
            return [
                args.reference_python.absolute(),
                "-EsB",
                source / COMMANDS[case.command],
            ]

        def candidate(case: Case) -> list[str | Path]:
            return [binary_dir / case.command]

        cases = [
            case for case in checks(args.reference_project) if case.command in commands
        ]
        closed_pipe_status = {
            ("deslop-observe", "saved run JSON"): 120,
            ("deslop-observe", "saved run text"): 1,
            ("deslop-calibrate", "plan text"): 120,
            ("deslop-calibrate", "case template"): 120,
            ("deslop-calibrate", "diagnostic report"): 120,
            ("deslop-make-battery", "explicit output"): 120,
            ("deslop-corpus-floors", "derive floors"): 120,
        }
        cases += [
            replace(
                case,
                name=f"{case.name} with a closed pipe",
                closed_stdout=True,
                status=status,
            )
            for case in cases
            if (status := closed_pipe_status.get((case.command, case.name))) is not None
        ]
        result = compare(cases, reference, candidate, root / "work")

        def checkout_reference(case: Case) -> list[str | Path]:
            return [
                args.reference_python.absolute(),
                "-sB",
                source.parent / COMMANDS[case.command],
            ]

        if "deslop" in commands:
            # Legacy launchers passed this installation's src/deslop.py to Python.
            # Stage the native binary at the same prefix for comparable frame paths.
            installed = source.parent / "bin" / "deslop"
            installed.parent.mkdir()
            shutil.copy2(binary_dir / "deslop", installed)
            result |= compare_unencodable_input(
                reference, lambda _: [installed], root / "work"
            )
        (source.parent / "pyproject.toml").touch()
        for script in COMMANDS.values():
            (source.parent / script).symlink_to(Path("src") / script)
        candidate_checkout = root / "candidate"
        candidate_checkout.mkdir()
        (candidate_checkout / "src").symlink_to(ROOT / "src", target_is_directory=True)
        result |= compare(
            list(checkout_stdio_checks(cases, commands)),
            checkout_reference,
            candidate,
            root / "work",
            checkout=candidate_checkout,
        )
        if "deslop" in commands:
            result |= compare_unencodable_input(
                checkout_reference,
                candidate,
                root / "work",
                checkout=source.parent,
            )
        return result


if __name__ == "__main__":
    raise SystemExit(main())
