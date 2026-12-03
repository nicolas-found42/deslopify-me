"""Compare stable saved-run fields from the synthetic editor parity scenarios."""

from __future__ import annotations

import hashlib
import json
import re
import runpy
from functools import cache
from itertools import groupby
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit

ABSENT = object()
PROVENANCE = ("evaluator_adapter", "evidence_origin", "sdk_version")
REQUEST_ID = re.compile(r"fixture-judge-\d+")
RECEIPT_FILE = re.compile(r"run/requests/(\d+)-(request|response)\.json")
DIGEST = re.compile(r"[0-9a-f]{64}")
LOG_CLOCK = re.compile(rb"(?m)^\[\s*\d+(?:\.\d+)?s\] ")
MEASURED_WRITER_TOTALS = ("ttft_s", "lat_s", "lat_max", "gen_s")


def canonical(value: Any) -> str:
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def digest(value: Any) -> str:
    return hashlib.sha256(canonical(value).encode()).hexdigest()


def measured_fields(row: dict, fields) -> None:
    for key in fields:
        if key in row:
            if type(row[key]) not in (int, float):
                raise ValueError(f"{key} must be a measured duration")
            row[key] = "<clock>"


def order_interleaved(rows, key):
    """Permute only contiguous baseline work across independent units."""
    result = []
    initial = True
    for group, items in groupby(rows, key=lambda row: key(row) is not None):
        block = list(items)
        if group and initial:
            # Stable ordering preserves the sequence of operations for each unit.
            result.extend(sorted(block, key=key))
            initial = False
        else:
            result.extend(block)
    return result


def style_event_unit(event: dict):
    if event.get("stage") == "search" and (
        event.get("kind") == "score_evidence"
        or (event.get("kind") == "jev_call" and event.get("op") == "score")
    ):
        return event["candidate_hash"]
    return None


def request_unit(pair: dict):
    return pair["request"].get("state", {}).get("context", {}).get("unit_index")


def verify_identity(metadata: dict, native: bool) -> None:
    context = metadata["scoring_context"]
    adapter = "typesafe_rust" if native else "typesafe_sdk"
    origin = "typesafe_rust_fixture" if native else "typesafe_sdk"
    if (
        metadata["evaluator_adapter"] != adapter
        or metadata["evidence_origin"] != origin
    ):
        raise ValueError("unexpected evaluator identity")
    if any(metadata[key] != context[key] for key in PROVENANCE):
        raise ValueError("run evaluator identity differs from its scoring context")
    endpoint = metadata.get("evaluator_endpoint")
    if native:
        location = urlsplit(endpoint or "")
        if (
            location.scheme != "http"
            or location.hostname != "127.0.0.1"
            or location.path != "/v1/systemone"
            or not metadata["sdk_version"].startswith("native-rust/")
        ):
            raise ValueError(
                "native receipt lost its Rust version or loopback endpoint"
            )
    elif endpoint is not None:
        raise ValueError("Python receipt unexpectedly has native endpoint metadata")


def verify_policy(metadata: dict, start: dict) -> str:
    context = metadata["scoring_context"]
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
    expected = digest(policy)
    if start["policy_hash"] != expected or metadata["policy_hash"] != expected:
        raise ValueError("saved policy hash does not bind the exact fixture policy")
    return expected


def rewrite_policy(node: Any, policy: str) -> None:
    if isinstance(node, dict):
        if node.get("policy_hash") == policy:
            node["policy_hash"] = "<verified policy>"
        for child in node.values():
            rewrite_policy(child, policy)
    elif isinstance(node, list):
        for child in node:
            rewrite_policy(child, policy)


def check_style_binding(binding: dict) -> None:
    if (
        set(binding) != {"sequence", "stage", "source_hash", "candidate_hash"}
        or type(binding["sequence"]) is not int
        or binding["sequence"] <= 0
        or not isinstance(binding["stage"], str)
        or not binding["stage"]
        or not all(
            DIGEST.fullmatch(binding[key]) for key in ("source_hash", "candidate_hash")
        )
    ):
        raise ValueError("invalid native style receipt binding")


def provider_pairs(files: dict[str, bytes], metadata: dict, native: bool):
    stored: dict[int, dict] = {}
    for path in list(files):
        matched = RECEIPT_FILE.fullmatch(path)
        if matched is None:
            continue
        ordinal, kind = matched.groups()
        if ordinal != f"{int(ordinal):05d}":
            raise ValueError(f"unexpected receipt filename {path}")
        pair = stored.setdefault(int(ordinal), {})
        if kind in pair:
            raise ValueError(f"duplicate {kind} receipt for request {ordinal}")
        pair[kind] = json.loads(files.pop(path))
    if sorted(stored) != list(range(1, len(stored) + 1)):
        raise ValueError("saved receipts have a gap in their request sequence")
    ids = {}
    pairs = []
    for index, pair in sorted(stored.items()):
        if "request" not in pair:
            raise ValueError(f"orphan saved response {index}")
        request = pair["request"]
        binding = request.get("score_binding")
        if native:
            for key in (*PROVENANCE, "evaluator_endpoint"):
                if request.pop(key, ABSENT) != metadata[key]:
                    raise ValueError(f"saved request {index} lost {key} binding")
            if binding is not None:
                check_style_binding(request.pop("score_binding"))
            elif "candidate_findings" in request.get("state", {}):
                raise ValueError(f"saved style request {index} has no score binding")
        if response := pair.get("response"):
            receipt_id = response.get("id", "")
            if not REQUEST_ID.fullmatch(receipt_id) or receipt_id in ids:
                raise ValueError(f"unexpected fixture response ID for request {index}")
            del response["id"]
            # Fixture IDs enumerate HTTP arrival order. Keep the full relation
            # between each score record and the request/response that produced it.
            ids[receipt_id] = (digest(pair), binding)
        pairs.append(pair)
    return pairs, ids


def bind_score_records(event: dict, ids, native: bool) -> None:
    for record in event["records"].values():
        for scored in (record, *record["evidence"]):
            receipt_id = scored.get("request_id")
            if receipt_id == "" and record["model"] == "code":
                continue
            proof = ids.get(receipt_id)
            if proof is None:
                raise ValueError(
                    f"score record references missing receipt {receipt_id!r}"
                )
            identity, binding = proof
            if native and (
                binding is None
                or binding["candidate_hash"] != record["candidate_hash"]
                or binding["source_hash"] != record["original_hash"]
                or binding["stage"] != event["stage"]
            ):
                raise ValueError("native scored result lost its request binding")
            scored["request_id"] = identity


def project_events(
    events: list[dict], ids, native: bool, concurrent: bool
) -> list[dict]:
    for event in events:
        measured_fields(event, ("t", "ts"))
        match event["kind"]:
            case "jev_call":
                measured_fields(event, ("wait", "seconds"))
            case "round":
                measured_fields(event, ("seconds",))
            case "try":
                measured_fields(event, ("seconds",))
                stages = event.get("stages", {})
                measured_fields(stages, stages.keys())
                measured_fields(event.get("writer", {}), ("ttft", "latency"))
            case "run_end":
                measured_fields(event, ("elapsed",))
                for writer in event["writers"].values():
                    measured_fields(writer, MEASURED_WRITER_TOTALS)
            case "score_evidence":
                bind_score_records(event, ids, native)
    if not concurrent:
        return events
    boundary = next(
        (i for i, e in enumerate(events) if e["kind"] == "round"), len(events)
    )
    return order_interleaved(events[:boundary], style_event_unit) + events[boundary:]


def project_history(history: dict) -> dict:
    for writer in history["model_stats"].values():
        measured_fields(writer, MEASURED_WRITER_TOTALS)
    for unit in history["units"]:
        if unit.get("changed_at") is not None:
            measured_fields(unit, ("changed_at",))
    return history


@cache
def reference_audit():
    source = Path(__file__).resolve().parents[1] / "src/policy/preservation.py"
    return runpy.run_path(str(source))["Audit"]


def verify_final_score_receipt(evaluation: dict, history: dict, events: list[dict]):
    metadata = evaluation["metadata"]
    receipt = metadata.pop("native_final_score_receipt", ABSENT)
    final = evaluation["final_verification"]
    if not final.get("final_verifier_checked"):
        if receipt is not ABSENT:
            raise ValueError("native final score receipt exists without a final score")
        return
    audit = next(
        event
        for event in events
        if event["kind"] == "semantic_audit" and event["stage"] == "final_verification"
    )
    score_records = [
        {parameter: row["score"] for parameter, row in event["records"].items()}
        for event in events
        if event["kind"] == "score_evidence"
        and event["stage"] in ("final_verification", "final_recheck")
    ]
    recheck = next(
        (
            event
            for event in events
            if event["kind"] == "recheck" and event["stage"] == "final_recheck"
        ),
        {},
    )
    final_scores = score_records[0].copy()
    readings = {}
    for parameter, summary in recheck.get("readings", {}).items():
        values = [result[parameter] for result in score_records[: len(summary)]]
        if (
            len(values) not in (2, 3)
            or [round(score, 4) for score in values] != summary
        ):
            raise ValueError("final score readings differ from the recheck event")
        readings[parameter] = values
        final_scores[parameter] = sorted(values)[(len(values) - 1) // 2]
    source = metadata["source_hash"]
    candidate = final["candidate_hash"]
    probabilities = audit["probabilities"]
    final_scores["faithful"] = (
        1.0
        if source == candidate
        else min(
            reference_audit()(probabilities, tuple(audit["expected"])).checked.values()
        )
    )
    local = {
        parameter: min(unit["scores"][parameter] for unit in history["units"])
        for parameter in final["parameters"]
    }
    expected = {
        "evidence_origin": metadata["evidence_origin"],
        "source_hash": source,
        "candidate_hash": candidate,
        "policy_hash": metadata["policy_hash"],
        "audit_scope": audit["scope"],
        "allow": [],
        "local_scores": local,
        "final_scores": final_scores,
        "final_recheck_readings": readings,
        "semantic_probabilities": probabilities,
    }
    if receipt is ABSENT:
        raise ValueError("native final score receipt is missing")
    if difference := first_difference(
        expected, receipt, "native_final_score_receipt", ("expected", "saved")
    ):
        raise ValueError(difference)
    combined = {
        parameter: row["score"] for parameter, row in final["parameters"].items()
    }
    if any(
        min(local[parameter], final_scores[parameter]) != score
        for parameter, score in combined.items()
    ):
        raise ValueError(
            "native final score receipt disagrees with combined evaluation"
        )


def project_report(data: bytes, policy: str) -> bytes:
    lines = data.splitlines(keepends=True)
    in_writer_table = False
    output = []
    for line in lines:
        if line.startswith(b"**Rounds:**"):
            line = re.sub(rb"(\*\*Elapsed:\*\* )[^|]+", rb"\1<clock> ", line)
        if line.startswith(b"**Certification:**"):
            line = line.replace(
                f"Policy: `{policy}`.".encode(), b"Policy: `<verified policy>`."
            )
        if line.startswith(b"## "):
            in_writer_table = line == b"## Writers\n"
        if in_writer_table and re.search(rb" \| \$\d+\.\d+ \| \d+\.\d+ s \| ", line):
            columns = line.split(b"|")
            if len(columns) == 13:
                columns[-4:-1] = [b" <clock> "] * 3
                line = b"|".join(columns)
        output.append(line)
    return b"".join(output)


def rendered_error(stderr: bytes, delivery_error: bytes | None) -> bytes:
    stderr = LOG_CLOCK.sub(b"[<clock>] ", stderr)
    if not delivery_error:
        return stderr
    # The source exception ends both transcripts. Keep its exact class, errno,
    # path, and preceding application log. Full interpreter frames remain in the
    # harness's raw comparison and on disk.
    marker = b"Traceback (most recent call last):\n"
    if marker in stderr:
        previous, traceback = stderr.split(marker, 1)
        if traceback.endswith(delivery_error):
            stderr = previous + delivery_error
    return stderr


def project(artifacts: dict[str, bytes], native: bool, concurrent: bool) -> dict:
    projected: dict = artifacts.copy()
    evaluation = json.loads(projected["run/evaluation.json"])
    metadata = evaluation["metadata"]
    verify_identity(metadata, native)
    events = list(map(json.loads, projected["run/events.jsonl"].splitlines()))
    history = json.loads(projected["run/history.json"])
    policy = verify_policy(
        metadata, next(e for e in events if e["kind"] == "run_start")
    )
    if native:
        verify_final_score_receipt(evaluation, history, events)
    pairs, ids = provider_pairs(projected, metadata, native)
    for key in PROVENANCE:
        del metadata[key]
        del metadata["scoring_context"][key]
    metadata.pop("evaluator_endpoint", None)

    rewrite_policy(evaluation, policy)
    rewrite_policy(events, policy)
    projected["run/evaluation.json"] = evaluation
    projected["run/events.jsonl"] = project_events(events, ids, native, concurrent)
    projected["run/history.json"] = project_history(history)
    projected["run/report.md"] = project_report(projected["run/report.md"], policy)
    if concurrent:
        boundary = next(
            (i for i, pair in enumerate(pairs) if request_unit(pair) is None),
            len(pairs),
        )
        pairs = sorted(pairs[:boundary], key=request_unit) + pairs[boundary:]
    projected["run/requests"] = pairs
    return projected


def first_difference(
    old: Any, new: Any, path: str, labels: tuple[str, str] = ("Python", "Rust")
) -> str | None:
    left, right = labels
    if isinstance(old, dict) and isinstance(new, dict):
        if old.keys() != new.keys():
            return f"{path} fields: {left} only {sorted(old.keys() - new.keys())!r}, {right} only {sorted(new.keys() - old.keys())!r}"
        for key in old:
            difference = first_difference(old[key], new[key], f"{path}.{key}", labels)
            if difference:
                return difference
    elif isinstance(old, list) and isinstance(new, list):
        if len(old) != len(new):
            return f"{path} length: {left} {len(old)}, {right} {len(new)}"
        for index, (a, b) in enumerate(zip(old, new)):
            difference = first_difference(a, b, f"{path}[{index}]", labels)
            if difference:
                return difference
    elif type(old) is not type(new) or old != new:
        return (
            f"{path} bytes differ ({left} {len(old)}, {right} {len(new)})"
            if isinstance(old, bytes) and isinstance(new, bytes)
            else f"{path}: {left} {old!r}, {right} {new!r}"
        )
    return None


def compare_artifacts(
    legacy: dict[str, bytes],
    native: dict[str, bytes],
    *,
    legacy_stderr: bytes,
    native_stderr: bytes,
    concurrent: bool,
    delivery_error: bytes | None,
) -> list[str]:
    projected = []
    for name, artifacts in (("python", legacy), ("rust", native)):
        try:
            projected.append(project(artifacts, name == "rust", concurrent))
        except (IndexError, KeyError, StopIteration, TypeError, ValueError) as error:
            return [f"{name} artifacts: {error}"]
    old, new = projected
    old["stderr"] = rendered_error(legacy_stderr, delivery_error)
    new["stderr"] = rendered_error(native_stderr, delivery_error)
    if old.keys() != new.keys():
        return [
            f"saved file inventory: Python added {sorted(old.keys() - new.keys())!r}, "
            f"Rust added {sorted(new.keys() - old.keys())!r}"
        ]
    differences = [first_difference(old[key], new[key], key) for key in sorted(old)]
    return [part for part in differences if part]
