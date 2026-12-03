"""Compare the installed Python and Rust benchmark commands against loopback fixtures."""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import tempfile
from dataclasses import dataclass
from pathlib import Path

from check_rust_edit import (
    KEY,
    ROOT,
    Exchange,
    ProviderFixture,
    Scenario,
    bytes_diff,
    serve,
)
from check_rust_edit_artifacts import verify_final_score_receipt

REFERENCE = """
import sys
from dataclasses import replace
from pathlib import Path

base, source, *args = sys.argv[1:]
sys.path.insert(0, source)
from benchmarks import labkit
from benchmarks import cli
import engine
import providers

engine.SYSTEMONE_BASE = labkit.SYSTEMONE_BASE = base
openrouter = providers.PROVIDERS["openrouter"]
providers.PROVIDERS["openrouter"] = replace(
    openrouter, base_url=f"{base}/v1", models_url=f"{base}/v1/models"
)
cli.HERE = Path.cwd()
sys.argv = ["bench.py", *args]
raise SystemExit(cli.main())
"""

EXPECTED_EMPTY = {"results.json", "summary.md", "observe.txt"}
JSON_RUNTIME_FIELDS = re.compile(
    rb'(?m)^( +)"(elapsed|evaluator_adapter|evidence_origin|policy_hash|sdk_version|seconds)": '
    rb'(?:"[^"\n]*"|[0-9]+(?:\.[0-9]+)?)(,?$)'
)
SUMMARY_TIME = re.compile(
    rb"(?m)(^\| h-clean-note \|[^\n]*? \| 0 \| )([0-9]+\.[0-9]+)( \| [^\n]+$)"
)
MEAN_TIME = re.compile(rb"(Mean seconds per text:\*\* )([0-9]+\.[0-9]+)")
OBSERVE_TIME = re.compile(
    rb"(time |Time since start |started at |took |\xc2\xb7 )([0-9]+\.[0-9]+)s"
)


@dataclass
class Receipt:
    stdout: bytes
    artifacts: dict[str, bytes]
    exchanges: tuple[Exchange, ...]
    base: str


def environment(work: Path, base: str) -> dict[str, str]:
    return {
        "HOME": str(work),
        "PATH": os.defpath,
        "LANG": "C.UTF-8",
        "TZ": "UTC",
        "TERM": "dumb",
        "COLUMNS": "80",
        "NO_COLOR": "1",
        "XDG_CONFIG_HOME": str(work),
        "OPENROUTER_API_KEY": KEY,
        "DESLOP_TEST_OPENROUTER_BASE": base,
        "HTTP_PROXY": base,
        "HTTPS_PROXY": base,
        "ALL_PROXY": base,
        "NO_PROXY": "127.0.0.1,localhost",
    }


def run(
    command: list[str], work: Path, env: dict[str, str]
) -> subprocess.CompletedProcess:
    return subprocess.run(
        command,
        cwd=work,
        env=env,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        check=False,
        timeout=30,
    )


def verify_fixture_binary(
    rust: Path, work: Path, base: str, fixture: ProviderFixture
) -> None:
    env = environment(work, base)
    env["DESLOP_TEST_OPENROUTER_BASE"] = "http://192.0.2.1"
    result = run([str(rust), "--ids", "missing", "--tag", "guard"], work, env)
    if (
        result.returncode != 1
        or result.stderr
        != b"ValueError: DESLOP_TEST_OPENROUTER_BASE must be a loopback HTTP or HTTPS URL\n"
        or fixture.exchanges
        or fixture.errors
    ):
        raise AssertionError(
            "Expected the Rust binary built with --features parity-fixtures "
            "to refuse a non-loopback address before sending any request."
        )


def receipt(
    command: list[str],
    work: Path,
    base: str,
    fixture: ProviderFixture,
) -> Receipt:
    work.mkdir()
    fixture.reset()
    result = run(command, work, environment(work, base))
    if result.returncode != 0 or result.stderr or fixture.errors:
        raise AssertionError(
            f"{command[0]} exited {result.returncode}; stderr {result.stderr!r}; "
            f"provider fixture errors {fixture.errors!r}"
        )
    directories = list((work / "bench").iterdir())
    if len(directories) != 1:
        raise AssertionError(f"expected one result folder, found {directories!r}")
    directory = directories[0]
    files = {
        file.relative_to(directory).as_posix(): file.read_bytes()
        for file in directory.rglob("*")
        if file.is_file()
    }
    path_line = f"results: {directory.resolve()}\n".encode()
    if not result.stdout.endswith(path_line):
        raise AssertionError(
            f"unexpected final benchmark line {result.stdout[-240:]!r}"
        )
    # Each invocation has its own temporary root and real clock.
    return Receipt(
        result.stdout.removesuffix(path_line),
        files,
        tuple(fixture.exchanges),
        base,
    )


def normalized_summary(data: bytes) -> bytes:
    data = SUMMARY_TIME.sub(rb"\1<seconds>\3", data)
    return MEAN_TIME.sub(rb"\1<seconds>", data)


def normalized_results(data: bytes) -> bytes:
    # Change only whole JSON fields that can contain runtime identity or clock data.
    return JSON_RUNTIME_FIELDS.sub(rb'\1"\2": "<runtime>"\3', data)


def normalized_observe(data: bytes, events: bytes) -> bytes:
    # The report orders this section by each operation's measured elapsed time.
    # Validate that order against this run before comparing the non-clock bytes.
    durations: dict[str, float] = {}
    for line in events.splitlines():
        event = json.loads(line)
        if event["kind"] == "jev_call":
            name = f"{event['op']}:{event['stage']}"
            durations[name] = round(
                durations.get(name, 0.0) + event.get("seconds", 0.0), 1
            )

    lines = data.splitlines(keepends=True)
    heading = b"Judge requests by operation\n"
    if durations:
        if lines.count(heading) != 1:
            raise AssertionError("expected a single judge operation section")
        start = lines.index(heading) + 1
        end = start + 2 * len(durations)
        records = list(zip(lines[start:end:2], lines[start + 1 : end : 2], strict=True))
        order = [name.rstrip(b"\n").decode("utf-8") for name, _ in records]
        expected = sorted(durations, key=lambda name: -durations[name])
        if order != expected or (end < len(lines) and lines[end] != b"\n"):
            raise AssertionError(
                f"judge operation order differs from run timings: {order!r}, expected {expected!r}"
            )
        lines[start:end] = [line for record in sorted(records) for line in record]
    return OBSERVE_TIME.sub(rb"\1<seconds>s", b"".join(lines))


def compare(left: Receipt, right: Receipt, *, empty: bool) -> None:
    def same(name: str, original: bytes, rust: bytes) -> None:
        if original != rust:
            raise AssertionError(f"{name}: {bytes_diff(original, rust)}")

    expected = (
        EXPECTED_EMPTY
        if empty
        else EXPECTED_EMPTY
        | {
            "h-clean-note/best.txt",
            "h-clean-note/evaluation.json",
            "h-clean-note/events.jsonl",
            "h-clean-note/history.json",
            "h-clean-note/observe.txt",
            "h-clean-note/report.md",
        }
    )
    for item in (left, right):
        if item.artifacts.keys() != expected:
            raise AssertionError(
                f"unexpected artifact names: {sorted(item.artifacts)!r}"
            )
        exchanges = [(req.method, req.path) for req in item.exchanges]
        routes = [] if empty else [("POST", "/v1/systemone")] * 13
        if exchanges != routes:
            raise AssertionError(f"expected {routes!r}, received {exchanges!r}")

    if empty:
        same("stdout before the generated results path", left.stdout, right.stdout)
        for name in sorted(expected):
            same(name, left.artifacts[name], right.artifacts[name])
        return

    for index, (original, candidate) in enumerate(
        zip(left.exchanges, right.exchanges), 1
    ):
        same(f"raw request body {index}", original.body, candidate.body)
    same(
        "stdout before the generated results path",
        normalized_summary(left.stdout),
        normalized_summary(right.stdout),
    )
    for name in ("h-clean-note/best.txt", "h-clean-note/history.json"):
        same(name, left.artifacts[name], right.artifacts[name])
    baseline = left.artifacts["results.json"]
    native = right.artifacts["results.json"]
    (row,) = json.loads(native)["rows"]
    fingerprint = row["evaluation_metadata"]
    endpoint = f"{right.base}/v1/systemone"
    assert fingerprint["evaluator_endpoint"] == endpoint
    assert fingerprint["evidence_origin"] == "typesafe_rust_fixture"
    assert fingerprint["evaluator_adapter"] == "typesafe_rust"
    evaluation = json.loads(right.artifacts["h-clean-note/evaluation.json"])
    assert fingerprint == evaluation["metadata"]
    history = json.loads(right.artifacts["h-clean-note/history.json"])
    event_rows = list(
        map(json.loads, right.artifacts["h-clean-note/events.jsonl"].splitlines())
    )
    verify_final_score_receipt(evaluation, history, event_rows)
    # Drop only the two verified Rust-specific values. Keep the original
    # whitespace, numbers and field order everywhere else in the report.
    native_text = native.decode()
    for key in ("evaluator_endpoint", "native_final_score_receipt"):
        marker = f',\n    "{key}": '
        assert native_text.count(marker) == 1 and marker.encode() not in baseline
        start = native_text.index(marker)
        value, end = json.JSONDecoder().raw_decode(native_text, start + len(marker))
        assert value == fingerprint[key]
        native_text = native_text[:start] + native_text[end:]
    same(
        "results.json",
        normalized_results(baseline),
        normalized_results(native_text.encode()),
    )
    same(
        "summary.md",
        normalized_summary(left.artifacts["summary.md"]),
        normalized_summary(right.artifacts["summary.md"]),
    )
    events = "h-clean-note/events.jsonl"
    for name in ("observe.txt", "h-clean-note/observe.txt"):
        same(
            name,
            normalized_observe(left.artifacts[name], left.artifacts[events]),
            normalized_observe(right.artifacts[name], right.artifacts[events]),
        )


def temperature_receipt(result: Receipt) -> tuple[tuple, tuple, list[float], list[str]]:
    (row,) = json.loads(result.artifacts["results.json"])["rows"]
    (terminal,) = (
        event
        for line in result.artifacts["h-clean-note/events.jsonl"].splitlines()
        if (event := json.loads(line))["kind"] == "run_end"
    )
    routes = [exchange.path for exchange in result.exchanges]
    temperatures = [
        json.loads(exchange.body)["temperature"]
        for exchange in result.exchanges
        if exchange.path == "/v1/chat/completions"
    ]
    row_fields = ("outcome", "outcome_code", "rounds", "writer_calls")
    terminal_fields = (
        "status",
        "outcome",
        "outcome_code",
        "rounds",
        "calls_gen",
        "calls_jev",
    )
    return (
        tuple(row[key] for key in row_fields),
        tuple(terminal[key] for key in terminal_fields),
        temperatures,
        routes,
    )


def check_temperature_ranges(
    workspace: Path, rust: Path, python: Path, source: Path
) -> None:
    edited = (
        "I missed the train at 8:15 again, so I'll be about twenty minutes late. "
        "Start without me. I have the slides on my laptop, and Priya has a copy "
        "if the projector acts up."
    )
    scenario = Scenario(
        "benchmark-temperatures",
        "",
        "",
        writer_text=edited,
        baseline_defect=True,
        baseline_marker="missed the 8:15 train",
    )
    ranges = (
        ("one", "0.2", "Random.uniform() missing 1 required positional argument: 'b'"),
        (
            "three",
            "0.2,0.5,0.7",
            "Random.uniform() takes 3 positional arguments but 4 were given",
        ),
        ("unicode", "٠.٢,０.５", None),
    )
    with serve(scenario) as (base, fixture):
        reference = [str(python), "-EsB", "-c", REFERENCE, base, str(source)]
        for label, temperature, error in ranges:
            options = [
                "--set",
                "heldout",
                "--ids",
                "h-clean-note",
                "--k",
                "1",
                "--patience",
                "1",
                "--writers",
                "parity/writer",
                f"--temp={temperature}",
            ]
            expected = temperature_receipt(
                receipt(
                    [*reference, *options],
                    workspace / f"temp-{label}-python",
                    base,
                    fixture,
                )
            )
            actual = temperature_receipt(
                receipt(
                    [str(rust), *options],
                    workspace / f"temp-{label}-rust",
                    base,
                    fixture,
                )
            )
            if expected != actual:
                raise AssertionError(
                    f"temperature range {label}: Python {expected!r}, Rust {actual!r}"
                )
            row, terminal, temperatures, routes = actual
            if error is None:
                if row[1:] != ("PASS", 1, 1) or temperatures != [0.4729112189429307]:
                    raise AssertionError(
                        f"Unicode temperature range did not reach one writer: {actual!r}"
                    )
                print(
                    f"temperature-unicode: matched writer temperature {temperatures[0]!r}"
                )
            else:
                if (
                    row != (f"ERROR TypeError: {error}", "INCOMPLETE", 0, 0)
                    or terminal
                    != ("error", f"ERROR: TypeError: {error}", "INCOMPLETE", 0, 0, 1)
                    or temperatures
                    or routes != ["/v1/systemone"] * 5
                ):
                    raise AssertionError(
                        f"temperature range {label} failed at the wrong stage: {actual!r}"
                    )
                print(
                    f"temperature-{label}: matched planning error before any writer request"
                )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "binary", type=Path, help="deslop-bench built with --features parity-fixtures"
    )
    parser.add_argument("--python", type=Path, default=ROOT / ".venv/bin/python")
    parser.add_argument("--source", type=Path, default=ROOT / "src")
    args = parser.parse_args()
    binary = args.binary.absolute()
    if not (binary.is_file() and os.access(binary, os.X_OK)):
        parser.error(f"missing executable {binary}")
    python = args.python.absolute()
    source = args.source.resolve()
    with tempfile.TemporaryDirectory(prefix="deslop-bench-parity-") as temporary:
        workspace = Path(temporary).resolve()
        # Keep running the guarded binary even if the checkout is rebuilt during the probe.
        rust = workspace / "candidate" / binary.name
        rust.parent.mkdir()
        shutil.copy2(binary, rust)
        with serve(Scenario("benchmark", "", "")) as (base, fixture):
            guard = workspace / "guard"
            guard.mkdir()
            verify_fixture_binary(rust, guard, base, fixture)
            reference = [str(python), "-EsB", "-c", REFERENCE, base, str(source)]
            invocations = (
                ("empty", ("--ids", "missing"), True),
                ("empty-one-temperature", ("--ids", "missing", "--temp=0.2"), True),
                ("empty-nan-budget", ("--ids", "missing", "--budget=nan"), True),
                ("empty-infinite-budget", ("--ids", "missing", "--budget=-inf"), True),
                (
                    "existing-heldout",
                    ("--set", "heldout", "--ids", "h-clean-note"),
                    False,
                ),
            )
            for name, options, empty in invocations:
                try:
                    original = receipt(
                        [*reference, *options],
                        workspace / f"{name}-python",
                        base,
                        fixture,
                    )
                    native = receipt(
                        [str(rust), *options], workspace / f"{name}-rust", base, fixture
                    )
                    compare(original, native, empty=empty)
                except (AssertionError, OSError, subprocess.TimeoutExpired) as error:
                    parser.exit(1, f"{name}: {error}\n")
                print(
                    f"{name}: exact output bytes for empty selection, zero requests"
                    if empty
                    else f"{name}: 13 ordered request bodies, exact best/history, "
                    "and matching benchmark reports after clock and provenance normalization"
                )
        try:
            check_temperature_ranges(workspace, rust, python, source)
        except (AssertionError, OSError, subprocess.TimeoutExpired) as error:
            parser.exit(1, f"{error}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
