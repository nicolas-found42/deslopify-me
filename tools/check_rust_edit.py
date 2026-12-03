"""Compare full Python and Rust editor runs against loopback provider fixtures."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
from collections import Counter
from contextlib import contextmanager
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Iterator

from check_rust_edit_artifacts import compare_artifacts

ROOT = Path(__file__).resolve().parents[1]
KEY = "parity-fixture-key"
JUDGE = "typesafe/jev-1.14-20261014"
WRITER = "parity/writer"
SOURCE = "The study included 24 participants in total.\n"
EDITED = "The study included 24 participants.\n"
LARGE_COUNTS = {
    "k": 10**350 + 123,
    "patience": 10**45 + 234,
    "polish": 10**33 + 345,
    "max_iters": 10**40 + 456,
    "unit_words": 10**65 + 567,
}
MULTI_UNIT = (
    "## Water samples\n\n"
    "The cooler held 12 water samples at 4 °C. "
    "The team recorded each temperature before removing the bottles from the cooler for processing.\n\n"
    "## Soil samples\n\n"
    "The cabinet held 18 soil samples. "
    "The team measured the water content before storing each bag in the second cabinet overnight.\n"
)

# This changes only the reference's provider addresses. Its actual application
# entrypoint, SDK clients, engine, report writer, and exit handling still run.
REFERENCE_BOOTSTRAP = """
import sys
from dataclasses import replace

base, source, *args = sys.argv[1:]
sys.path.insert(0, source)
import deslop
import engine
import providers

engine.SYSTEMONE_BASE = base
for pid in ("openrouter", "groq"):
    provider_base = f"{base}/groq" if pid == "groq" else base
    providers.PROVIDERS[pid] = replace(
        providers.PROVIDERS[pid],
        base_url=f"{provider_base}/v1",
        models_url=f"{provider_base}/v1/models",
    )
sys.argv = ["deslop.py", *args]
raise SystemExit(deslop.main())
"""


@dataclass(frozen=True)
class Scenario:
    name: str
    source: str
    output: str
    writer_text: str = EDITED
    baseline_defect: bool = False
    low_waivers: bool = False
    baseline_marker: str = "in total"
    semantic_defect: bool = False
    final_semantic_defect: bool = False
    unlisted_writer: bool = False
    final_defect: bool = False
    invalid_audit: bool = False
    invalid_score: bool = False
    writer_error: bool = False
    expected_exit: int = 0
    expected_outcome: str = "PASS"
    expected_tries: tuple[str, ...] = ()
    min_writes: int = 0
    unit_words: int | None = None
    destination: str | None = None
    clipboard: bool | None = None
    delivery_error: bytes = b""
    oversized_counts: bool = False


SCENARIOS = (
    Scenario("clean-source", EDITED, EDITED),
    Scenario("write-output-file", EDITED, EDITED, destination="edited output.txt"),
    Scenario("copy-via-fallback", EDITED, EDITED, clipboard=True),
    Scenario("copy-without-helper", EDITED, EDITED, clipboard=False),
    Scenario(
        "missing-output-directory",
        EDITED,
        EDITED,
        destination="missing/result.txt",
        expected_exit=1,
        delivery_error=b"FileNotFoundError: [Errno 2] No such file or directory: 'missing/result.txt'\n",
    ),
    Scenario("large-integer-counts", EDITED, EDITED, oversized_counts=True),
    Scenario("unlisted-openrouter-writer", EDITED, EDITED, unlisted_writer=True),
    Scenario("multi-unit-markdown", MULTI_UNIT, MULTI_UNIT, unit_words=20),
    Scenario(
        "writer-edit",
        SOURCE,
        EDITED,
        baseline_defect=True,
        low_waivers=True,
        min_writes=1,
        expected_tries=("scored",),
    ),
    Scenario(
        "protected-number",
        SOURCE,
        SOURCE,
        writer_text="The study included 42 participants.\n",
        baseline_defect=True,
        expected_exit=1,
        expected_outcome="INCOMPLETE",
        expected_tries=("gates",),
        min_writes=1,
    ),
    Scenario(
        "semantic-rejection",
        SOURCE,
        SOURCE,
        writer_text="The study excluded 24 participants.\n",
        baseline_defect=True,
        semantic_defect=True,
        expected_exit=1,
        expected_outcome="INCOMPLETE",
        expected_tries=("semantic",),
        min_writes=1,
    ),
    Scenario(
        "final-meaning-rejection",
        SOURCE,
        SOURCE,
        baseline_defect=True,
        final_semantic_defect=True,
        expected_exit=1,
        expected_outcome="FAIL",
        expected_tries=("scored",),
        min_writes=1,
    ),
    Scenario(
        "fresh-style-rejection",
        EDITED,
        EDITED,
        final_defect=True,
        expected_exit=1,
        expected_outcome="FAIL",
    ),
    Scenario(
        "incomplete-final-audit",
        EDITED,
        EDITED,
        invalid_audit=True,
        expected_exit=1,
        expected_outcome="INCOMPLETE",
    ),
    Scenario(
        "writer-error",
        SOURCE,
        SOURCE,
        baseline_defect=True,
        writer_error=True,
        expected_exit=1,
        expected_outcome="INCOMPLETE",
        expected_tries=("writer_other",),
        min_writes=1,
    ),
    Scenario(
        "incomplete-baseline",
        EDITED,
        "",
        invalid_score=True,
        expected_exit=1,
        expected_outcome="INCOMPLETE",
    ),
)


@dataclass(frozen=True)
class Exchange:
    method: str
    path: str
    body: bytes
    headers: tuple[tuple[str, str], ...]


@dataclass
class ProviderFixture:
    scenario: Scenario
    exchanges: list[Exchange] = field(default_factory=list)
    errors: list[str] = field(default_factory=list)
    lock: threading.Lock = field(default_factory=threading.Lock)
    audits: int = 0
    catalog: list[dict] | None = None

    def record(self, exchange: Exchange) -> int:
        with self.lock:
            self.exchanges.append(exchange)
            return len(self.exchanges)

    def reset(self) -> None:
        with self.lock:
            self.exchanges.clear()
            self.errors.clear()
            self.audits = 0

    def response(self, request: Exchange, ordinal: int) -> tuple[int, str, bytes]:
        if (
            self.catalog is not None
            and request.method == "GET"
            and request.path in {"/v1/models", "/groq/v1/models"}
        ):
            return json_response({"data": self.catalog})
        if request.method == "GET" and request.path == "/v1/models":
            return json_response(
                {
                    "data": [
                        {
                            "id": WRITER,
                            "name": "Synthetic parity writer",
                            "context_length": 4096,
                            "pricing": {
                                "prompt": "0.00000005",
                                "completion": "0.00000008",
                            },
                            "architecture": {
                                "input_modalities": ["text"],
                                "output_modalities": ["text"],
                            },
                        }
                    ]
                }
            )
        if request.method == "POST" and request.path == "/v1/chat/completions":
            payload = json.loads(request.body)
            if payload["model"] != WRITER or payload["stream"] is not True:
                raise ValueError("unexpected writer model or response mode")
            if self.scenario.writer_error:
                return json_response(
                    {
                        "error": {
                            "message": "Synthetic writer error",
                            "type": "invalid_request_error",
                        }
                    },
                    400,
                )
            return 200, "text/event-stream", writer_reply(self.scenario.writer_text)
        if request.method == "POST" and request.path == "/v1/systemone":
            payload = json.loads(request.body)
            if payload["model"] != JUDGE:
                raise ValueError("unexpected judge model")
            with self.lock:
                if "preserved_0" in payload["questions"]:
                    self.audits += 1
                audits = self.audits
            return json_response(judge_reply(self.scenario, payload, ordinal, audits))
        raise ValueError(f"unexpected provider request {request.method} {request.path}")


def json_response(value: dict, code: int = 200) -> tuple[int, str, bytes]:
    body = json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()
    return code, "application/json", body


def writer_reply(text: str) -> bytes:
    content = json.dumps(
        {"text": text.strip(), "change": "Synthetic writer returned the fixture edit."},
        ensure_ascii=False,
        separators=(",", ":"),
    )
    metadata = {
        "id": "fixture-chat-reply",
        "object": "chat.completion.chunk",
        "created": 1,
        "model": WRITER,
    }
    parts = [
        {**metadata, "choices": [{"index": 0, "delta": {"content": content[:20]}}]},
        {**metadata, "choices": [{"index": 0, "delta": {"content": content[20:]}}]},
        {
            **metadata,
            "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
        },
        {
            **metadata,
            "choices": [],
            "usage": {
                "prompt_tokens": 175,
                "completion_tokens": 20,
                "total_tokens": 195,
                "cost": 0.00001035,
            },
        },
    ]
    return b"".join(b"data: " + json_response(part)[2] + b"\n\n" for part in parts) + (
        b"data: [DONE]\n\n"
    )


def judge_reply(scenario: Scenario, payload: dict, ordinal: int, audits: int) -> dict:
    state = payload["state"]
    questions = payload["questions"]
    answers = {}
    for key, question in questions.items():
        kind = question["type"]
        instructions = question.get("instructions")
        instruction = instructions if isinstance(instructions, dict) else {}
        if kind == "score":
            levels = question["criteria"]
            best = len(levels) - 1
            answers[key] = {
                "type": "score",
                "score": float(best),
                "confidence": 1.0,
                "legend": {str(index): level for index, level in enumerate(levels)},
                "probabilities": {
                    str(index): float(index == best) for index in range(len(levels))
                },
            }
        elif kind == "choice":
            options = question["criteria"]
            keys = (
                tuple(options)
                if isinstance(options, dict)
                else tuple(str(index) for index in range(len(options)))
            )
            answer = "none" if "none" in keys else keys[0]
            answers[key] = {
                "type": "choice",
                "choice": answer,
                "confidence": 1.0,
                "probabilities": {key: float(key == answer) for key in keys},
            }
        elif kind == "noul":
            if "rewrite" in state or "rewrite_hash" in state:
                rewritten = [
                    state.get("rewrite", ""),
                    *state.get("rewritten_passages", []),
                ]
                unit_defect = scenario.semantic_defect and any(
                    "excluded" in passage for passage in rewritten
                )
                document_defect = (
                    scenario.final_semantic_defect
                    and audits > 1
                    and "rewrite_hash" in state
                )
                value = 0.03 if unit_defect or document_defect else 0.99
                if scenario.low_waivers and key.startswith(
                    ("content_free_", "deletable_")
                ):
                    value = 0.03
            else:
                has_rubric = "scope" in instruction and "data_boundary" in instruction
                final = (
                    "review" in instruction
                    or state.get("context", {}).get("scope") == "document"
                )
                source_fails = (
                    scenario.baseline_defect
                    and scenario.baseline_marker in state.get("text", "")
                )
                if has_rubric:
                    value = (
                        0.80
                        if key == "voice"
                        and (source_fails or (final and scenario.final_defect))
                        else 0.01
                    )
                elif "__sentence_" in key:
                    value = 0.99
                elif "Could a small edit" in instruction.get("question", ""):
                    value = 0.99
                else:
                    value = 0.01
            answers[key] = {"type": "noul", "noul": value}
        else:
            raise ValueError(f"unsupported synthetic judgement type {kind!r}")

    is_audit = "original_passages" in state
    is_style = "candidate_findings" in state
    if (scenario.invalid_audit and is_audit) or (scenario.invalid_score and is_style):
        # A schema-valid response omits a declared ID. Both real adapters must
        # reject it before treating any other answer as acceptance evidence.
        answers.pop(next(iter(answers)))
    return {
        "id": f"fixture-judge-{ordinal:04d}",
        "model": JUDGE,
        "answers": answers,
        "usage": {"input_tokens": 123, "output_tokens": 11, "cost": 0.000125},
    }


@contextmanager
def serve(
    scenario: Scenario, *, catalog: list[dict] | None = None
) -> Iterator[tuple[str, ProviderFixture]]:
    fixture = ProviderFixture(scenario, catalog=catalog)

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *_args) -> None:
            pass

        def do_CONNECT(self) -> None:
            # The same loopback server is the fallback HTTP proxy. An accidental
            # attempt to reach a live HTTPS host is recorded and denied.
            with fixture.lock:
                fixture.errors.append(f"blocked external connection to {self.path}")
            self.send_error(502, "The fixture has no external network backend")

        def do_GET(self) -> None:
            self.reply()

        def do_POST(self) -> None:
            self.reply()

        def reply(self) -> None:
            try:
                if self.headers.get("Authorization") != f"Bearer {KEY}":
                    raise ValueError(
                        "provider fixture requires its synthetic authorization"
                    )
                size = int(self.headers.get("Content-Length", "0"))
                if not 0 <= size <= 4_000_000:
                    raise ValueError("invalid fixture request size")
                request = Exchange(
                    self.command,
                    self.path,
                    self.rfile.read(size),
                    tuple(self.headers.raw_items()),
                )
                status, content_type, body = fixture.response(
                    request, fixture.record(request)
                )
            except (KeyError, ValueError, TypeError) as error:
                with fixture.lock:
                    fixture.errors.append(str(error))
                status, content_type, body = json_response({"error": str(error)}, 400)
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            try:
                self.wfile.write(body)
            except (BrokenPipeError, ConnectionResetError):
                pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(
            target=server.serve_forever, args=(0.02,), daemon=True
        )
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}", fixture
        finally:
            server.shutdown()
            thread.join()


@dataclass(frozen=True)
class Receipt:
    status: int
    stdout: bytes
    stderr: bytes
    artifacts: dict[str, bytes]
    exchanges: list[Exchange]
    errors: list[str]

    def events(self) -> list[dict]:
        return [
            json.loads(line)
            for line in self.artifacts.get("run/events.jsonl", b"").splitlines()
        ]


def execute(
    scenario: Scenario,
    implementation: str,
    rust: Path | None,
    reference_python: Path,
    reference_source: Path,
    work: Path,
    base: str,
    backend: ProviderFixture,
) -> Receipt:
    work.mkdir()
    try:
        (work / "input.txt").write_text(scenario.source, encoding="utf-8")
        (work / "home").mkdir()
        argv = [
            "input.txt",
            "--out-dir",
            "run",
            "--writers",
            WRITER,
            "--k",
            "1",
            "--max-rounds",
            "1",
            "--budget",
            "0",
            "--patience",
            "1",
        ]
        if scenario.unit_words is not None:
            argv.extend(("--unit-words", str(scenario.unit_words)))
        if scenario.destination is not None:
            argv.extend(("--output", scenario.destination))
        search_path = os.defpath
        if scenario.clipboard is not None:
            argv.append("--copy")
            helpers = work / "clipboard-tools"
            helpers.mkdir()
            search_path = str(helpers)
            if scenario.clipboard:
                for name, body in (
                    ("pbcopy", "exit 1"),
                    ("wl-copy", "/bin/cat >> clipboard.bin"),
                ):
                    helper = helpers / name
                    helper.write_text(f"#!/bin/sh\n{body}\n", encoding="utf-8")
                    helper.chmod(0o700)
        if scenario.oversized_counts:
            for key, value in LARGE_COUNTS.items():
                argv.extend(("--" + key.replace("_", "-"), str(value)))
        if not scenario.unlisted_writer:
            argv.extend(("--price", f"{WRITER}=0.05,0.08"))
        if implementation == "python":
            command = [
                str(reference_python),
                "-EsB",
                "-c",
                REFERENCE_BOOTSTRAP,
                base,
                str(reference_source),
                *argv,
            ]
        else:
            assert rust is not None
            command = [str(rust), *argv]
        environment = {
            "HOME": str(work / "home"),
            "PATH": search_path,
            "LANG": "C.UTF-8",
            "TZ": "UTC",
            "TERM": "dumb",
            "NO_COLOR": "1",
            "XDG_CONFIG_HOME": str(work / "home"),
            "OPENROUTER_API_KEY": KEY,
            "DESLOP_TEST_OPENROUTER_BASE": base,
            "HTTP_PROXY": base,
            "HTTPS_PROXY": base,
            "ALL_PROXY": base,
            "NO_PROXY": "127.0.0.1,localhost",
        }
        process = subprocess.run(
            command,
            cwd=work,
            env=environment,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            check=False,
            timeout=45,
        )
        artifacts = {
            path.relative_to(work).as_posix(): path.read_bytes()
            for path in sorted((work / "run").rglob("*"))
            if path.is_file()
        }
        if scenario.destination and (work / scenario.destination).is_file():
            artifacts[scenario.destination] = (work / scenario.destination).read_bytes()
        clipboard = work / "clipboard.bin"
        if clipboard.is_file():
            artifacts["clipboard.bin"] = clipboard.read_bytes()
        return Receipt(
            process.returncode,
            process.stdout,
            process.stderr,
            artifacts,
            backend.exchanges.copy(),
            backend.errors.copy(),
        )
    finally:
        shutil.rmtree(work)


def probe(scenario: Scenario, receipt: Receipt) -> list[str]:
    problems = list(receipt.errors)
    if receipt.status != scenario.expected_exit:
        problems.append(
            f"exit {receipt.status}, expected {scenario.expected_exit}. "
            f"stderr tail {receipt.stderr[-350:]!r}"
        )
    expected_stdout = (
        b""
        if scenario.destination or scenario.clipboard is not None
        else scenario.output.encode()
    )
    if receipt.stdout != expected_stdout:
        problems.append(f"unexpected stdout: {receipt.stdout!r}")
    if scenario.destination:
        expected_file = None if scenario.delivery_error else scenario.output.encode()
        if receipt.artifacts.get(scenario.destination) != expected_file:
            problems.append("output destination differs from the expected file bytes")
    if scenario.delivery_error and not receipt.stderr.endswith(scenario.delivery_error):
        problems.append("delivery failed without the expected final exception line")
    if scenario.clipboard is not None:
        expected_copy, notice = (
            (scenario.output.encode(), b"copied to the clipboard")
            if scenario.clipboard
            else (None, b"no clipboard tool found; result not copied")
        )
        if receipt.artifacts.get("clipboard.bin") != expected_copy:
            problems.append("clipboard did not receive the expected bytes exactly once")
        if receipt.stderr.splitlines().count(notice) != 1:
            problems.append("missing or repeated clipboard delivery notice")
    counts = Counter(exchange.path for exchange in receipt.exchanges)
    if scenario.unlisted_writer and counts["/v1/models"] != 0:
        problems.append(
            "unlisted OpenRouter writer unexpectedly requested catalog pricing"
        )
    if counts["/v1/systemone"] == 0:
        problems.append("no judge requests reached the loopback server")
    if counts["/v1/chat/completions"] < scenario.min_writes:
        problems.append(
            f"expected {scenario.min_writes} or more writer requests; saw {counts}"
        )
    if receipt.artifacts.get("run/input.txt") != scenario.source.encode():
        problems.append("run/input.txt did not retain the exact source")
    source_or_edit = scenario.output or scenario.source
    if receipt.artifacts.get("run/best.txt") != source_or_edit.encode():
        problems.append("run/best.txt did not retain the expected best output")
    events = receipt.events()
    outcomes = [
        event.get("outcome_code") for event in events if event.get("kind") == "run_end"
    ]
    if outcomes != [scenario.expected_outcome]:
        problems.append(
            f"run outcomes {outcomes!r}, expected {[scenario.expected_outcome]!r}"
        )
    tries = tuple(
        event.get("outcome") for event in events if event.get("kind") == "try"
    )
    if tries != scenario.expected_tries:
        problems.append(f"try outcomes {tries!r}, expected {scenario.expected_tries!r}")
    if scenario.oversized_counts and receipt.status == 0:
        start = next(event for event in events if event["kind"] == "run_start")
        for key in ("k", "patience", "polish"):
            if type(start[key]) is not int or start[key] != LARGE_COUNTS[key]:
                problems.append(f"run_start did not preserve the integer {key}")
        if counts["/v1/chat/completions"]:
            problems.append("already-clean draft used the writer with oversized counts")
        metadata = json.loads(receipt.artifacts["run/evaluation.json"])["metadata"]
        context = dict(metadata["scoring_context"])
        if context["unit_words"] != str(LARGE_COUNTS["unit_words"]):
            problems.append("evaluation scoring context lost the exact unit_words")
        context["unit_words"] = str(LARGE_COUNTS["unit_words"])
        policy = dict(
            schema_version=metadata["schema_version"],
            parameters=metadata["parameters"],
            profile=start["profile"],
            audience=context["audience"],
            allow=[],
            model=start["judge"],
            semantic_floor=start["semantic_floor"],
            floors=start["floors"],
            scoring_context=context,
        )
        expected_hash = hashlib.sha256(
            json.dumps(
                policy, sort_keys=True, ensure_ascii=False, separators=(",", ":")
            ).encode()
        ).hexdigest()
        if (
            metadata["policy_hash"] != expected_hash
            or start["policy_hash"] != expected_hash
        ):
            problems.append("policy hash does not bind the exact scoring context")
    return problems


def bytes_diff(legacy: bytes, native: bytes) -> str:
    first = next(
        (index for index, pair in enumerate(zip(legacy, native)) if pair[0] != pair[1]),
        min(len(legacy), len(native)),
    )
    start = max(first - 20, 0)
    end = first + 70
    return f"byte {first} (Python {len(legacy)}, Rust {len(native)}): {legacy[start:end]!r} versus {native[start:end]!r}"


@dataclass(frozen=True)
class Difference:
    category: str
    description: str


PROVENANCE_FIELDS = {
    "evaluator_adapter",
    "evidence_origin",
    "policy_hash",
    "sdk_version",
}


CLOCK_FIELDS = {
    "ttft_s",
    "lat_max",
    "lat_s",
    "gen_s",
    "changed_at",
    "elapsed",
    "ended",
    "finished_at",
    "latency",
    "seconds",
    "started",
    "started_at",
    "t",
    "tps",
    "ts",
    "ttft",
    "wait",
    "wall_s",
}


def changed_keys(old, new, key: str = "") -> Iterator[str]:
    if isinstance(old, dict) and isinstance(new, dict) and old.keys() == new.keys():
        for child in old:
            label = f"stages.{child}" if key == "stages" else child
            yield from changed_keys(old[child], new[child], label)
    elif isinstance(old, list) and isinstance(new, list) and len(old) == len(new):
        for item, counterpart in zip(old, new):
            yield from changed_keys(item, counterpart, key)
    elif type(old) is not type(new) or old != new:
        yield key


def json_difference(old: bytes, new: bytes, lines: bool = False) -> str:
    try:
        first = (
            [json.loads(line) for line in old.splitlines()]
            if lines
            else json.loads(old)
        )
        second = (
            [json.loads(line) for line in new.splitlines()]
            if lines
            else json.loads(new)
        )
    except (json.JSONDecodeError, UnicodeDecodeError):
        return "content"
    keys = set(changed_keys(first, second))
    if not keys:
        return "JSON serialization"
    non_clock = {
        key for key in keys if key not in CLOCK_FIELDS and not key.startswith("stages.")
    }
    if not non_clock:
        return "JSON clock fields"
    if keys <= PROVENANCE_FIELDS:
        return "JSON provenance fields"
    if non_clock <= PROVENANCE_FIELDS:
        return "JSON clock and provenance fields"
    return "JSON values"


def body_matches(legacy: Receipt, native: Receipt) -> tuple[int, int, int]:
    def packets(receipt: Receipt):
        return [(item.method, item.path, item.body) for item in receipt.exchanges]

    old, new = packets(legacy), packets(native)
    same_position = sum(first == second for first, second in zip(old, new))
    same_multiset = sum((Counter(old) & Counter(new)).values())
    return same_position, same_multiset, max(len(old), len(new))


def compare(legacy: Receipt, native: Receipt) -> list[Difference]:
    differences = []
    if legacy.status != native.status:
        differences.append(
            Difference("exit status", f"Python {legacy.status}, Rust {native.status}")
        )
    for name in ("stdout", "stderr"):
        old, new = getattr(legacy, name), getattr(native, name)
        if old != new:
            differences.append(Difference(name, bytes_diff(old, new)))
    for path in sorted(legacy.artifacts.keys() | native.artifacts.keys()):
        old, new = legacy.artifacts.get(path), native.artifacts.get(path)
        if old is None or new is None:
            differences.append(
                Difference(
                    "artifact missing",
                    f"{path} missing from {'Python' if old is None else 'Rust'}",
                )
            )
        elif old != new:
            category = (
                json_difference(old, new, lines=path.endswith(".jsonl"))
                if path.endswith((".json", ".jsonl"))
                else "artifact bytes"
            )
            differences.append(Difference(category, f"{path}: {bytes_diff(old, new)}"))
    if len(legacy.exchanges) != len(native.exchanges):
        differences.append(
            Difference(
                "HTTP request count",
                f"Python {len(legacy.exchanges)}, Rust {len(native.exchanges)}",
            )
        )
    for index, (old, new) in enumerate(zip(legacy.exchanges, native.exchanges), 1):
        position = f"request {index} {old.method} {old.path}"
        if (old.method, old.path) != (new.method, new.path):
            differences.append(
                Difference("HTTP route", f"{position}, Rust {new.method} {new.path}")
            )
            continue
        if old.headers != new.headers:
            python = Counter((name.casefold(), value) for name, value in old.headers)
            rust = Counter((name.casefold(), value) for name, value in new.headers)
            differing_names = sorted(
                {name for name, _ in set(python - rust) | set(rust - python)}
            )
            if differing_names:
                differences.append(
                    Difference(
                        "HTTP header values",
                        f"{position}: {', '.join(differing_names)}",
                    )
                )
            else:
                differences.append(Difference("HTTP header serialization", position))
        if old.body != new.body:
            category = json_difference(old.body, new.body)
            differences.append(
                Difference(category, f"{position}: {bytes_diff(old.body, new.body)}")
            )
    return differences


def keep_receipt(receipt: Receipt, directory: Path) -> None:
    requests = directory / "HTTP"
    requests.mkdir(parents=True)
    (directory / "status.txt").write_text(f"{receipt.status}\n")
    (directory / "stdout").write_bytes(receipt.stdout)
    (directory / "stderr").write_bytes(receipt.stderr)
    for path, data in receipt.artifacts.items():
        destination = directory / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(data)
    for index, request in enumerate(receipt.exchanges, 1):
        prefix = requests / f"{index:05d}"
        lines = [f"{request.method} {request.path}"]
        lines.extend(f"{name}: {value}" for name, value in request.headers)
        prefix.with_suffix(".headers").write_text("\n".join(lines) + "\n")
        prefix.with_suffix(".body").write_bytes(request.body)


def summary(receipt: Receipt) -> str:
    events = receipt.events()
    outcome = next(
        (
            event.get("outcome_code")
            for event in reversed(events)
            if event.get("kind") == "run_end"
        ),
        None,
    )
    tries = [event.get("outcome") for event in events if event.get("kind") == "try"]
    paths = Counter(exchange.path.rsplit("/", 1)[-1] for exchange in receipt.exchanges)
    return (
        f"exit={receipt.status} outcome={outcome} "
        f"requests={dict(paths)} tries={tries} artifacts={len(receipt.artifacts)}"
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rust_bin", type=Path, nargs="?")
    parser.add_argument("--reference-only", action="store_true")
    parser.add_argument(
        "--check-outcomes",
        action="store_true",
        help="gate on scenario assertions and request bodies, while still reporting all raw differences",
    )
    parser.add_argument(
        "--check-artifact-structure",
        action="store_true",
        help="gate on outcomes, request bodies, and saved-artifact structure with explicit timing and receipt-identity allowances",
    )
    parser.add_argument("--reference-python", type=Path, default=Path(sys.executable))
    parser.add_argument("--reference-project", type=Path, default=ROOT)
    parser.add_argument(
        "--case", action="append", choices=[case.name for case in SCENARIOS]
    )
    parser.add_argument(
        "--show", type=int, default=8, help="differences to display per case"
    )
    parser.add_argument(
        "--receipt-dir",
        type=Path,
        help="new directory for captured synthetic artifacts and requests",
    )
    args = parser.parse_args()
    if args.reference_only and args.check_artifact_structure:
        parser.error("artifact comparison requires both implementations")
    if not args.reference_only and args.rust_bin is None:
        parser.error("supply the deslop binary built with --features parity-fixtures")
    rust = args.rust_bin.resolve() if args.rust_bin else None
    if rust is not None and not (rust.is_file() and os.access(rust, os.X_OK)):
        parser.error(f"missing executable {rust}")
    if args.receipt_dir:
        args.receipt_dir.mkdir(parents=True, exist_ok=False)
    total = exact = comparable = errors = 0
    with tempfile.TemporaryDirectory(prefix="deslop edit parity ") as folder:
        root = Path(folder)
        if rust is not None:
            # Compare one executable even if another task rebuilds the checkout
            # with a different feature set while this harness is running.
            candidate = root / "candidate"
            copied = candidate / "bin" / rust.name
            copied.parent.mkdir(parents=True)
            shutil.copy2(rust, copied)
            relative_resources = Path("src/policy/resources")
            installed_resources = rust.parent.parent / relative_resources
            if installed_resources.is_dir():
                shutil.copytree(installed_resources, candidate / relative_resources)
            rust = copied
        reference_source = root / "reference" / "src"
        shutil.copytree(
            args.reference_project.resolve() / "src",
            reference_source,
            ignore=shutil.ignore_patterns("__pycache__"),
        )
        for scenario in SCENARIOS:
            if args.case and scenario.name not in args.case:
                continue
            total += 1
            print(scenario.name, flush=True)
            receipts = []
            with serve(scenario) as (base, backend):
                for implementation in (
                    ("python",) if args.reference_only else ("python", "rust")
                ):
                    receipt = execute(
                        scenario,
                        implementation,
                        rust,
                        args.reference_python.absolute(),
                        reference_source,
                        root / "work",
                        base,
                        backend,
                    )
                    receipts.append(receipt)
                    backend.reset()
                    if args.receipt_dir:
                        keep_receipt(
                            receipt, args.receipt_dir / scenario.name / implementation
                        )
                    print(f"  {implementation}: {summary(receipt)}")
                    problems = probe(scenario, receipt)
                    for problem in problems:
                        print(f"    {problem}")
                    errors += len(problems)
            if len(receipts) == 2:
                ordered, multiset, count = body_matches(*receipts)
                print(
                    f"  HTTP request bodies: {ordered}/{count} match in order, "
                    f"{multiset}/{count} match as a multiset"
                )
                if multiset != count or (
                    scenario.unit_words is None and ordered != count
                ):
                    print("    request bodies differ")
                    errors += 1
                if args.check_artifact_structure:
                    structured = compare_artifacts(
                        receipts[0].artifacts,
                        receipts[1].artifacts,
                        legacy_stderr=receipts[0].stderr,
                        native_stderr=receipts[1].stderr,
                        concurrent=scenario.unit_words is not None,
                        delivery_error=scenario.delivery_error,
                    )
                    if structured:
                        errors += len(structured)
                        for detail in structured:
                            print(f"    artifact structure differs: {detail}")
                    else:
                        comparable += 1
                        print("  saved-artifact structure matches")
                differences = compare(*receipts)
                if differences:
                    counts = Counter(difference.category for difference in differences)
                    print(f"  {len(differences)} exact differences: {dict(counts)}")
                    for difference in differences[: max(args.show, 0)]:
                        print(f"    {difference.category}: {difference.description}")
                else:
                    exact += 1
                    print("  exact match")
    print(f"{total} fixture cases, {errors} scenario assertion failures.")
    if args.check_artifact_structure:
        print(f"{comparable}/{total} cases matched saved-artifact structure.")
    if not args.reference_only:
        print(f"{exact}/{total} cases matched all observed bytes and exit statuses.")
    require_exact = (
        not args.reference_only
        and not args.check_outcomes
        and not args.check_artifact_structure
    )
    return int(errors > 0 or (require_exact and exact != total))


if __name__ == "__main__":
    raise SystemExit(main())
