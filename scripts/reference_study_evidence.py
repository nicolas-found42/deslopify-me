"""Bind a study comparison to captured provider traffic and native run records."""

import json
import math
import re
from collections import Counter
from datetime import UTC, datetime
from hashlib import sha256

import reference_study_ollama as ollama

CHAT = "/v1/chat/completions"
DECISION = "/v1/systemone"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def timestamp(value):
    time = datetime.fromisoformat(value)
    require(time.tzinfo is not None, "a run timestamp lacks an explicit timezone")
    return time.astimezone(UTC)


def now():
    return datetime.now(UTC).isoformat()


def hash_bytes(data):
    return sha256(data).hexdigest()


def hash_field(value):
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value) is not None


def read_json(path):
    return json.loads(path.read_bytes())


def checked_file(directory, filename, expected_hash):
    data = directory.joinpath(filename).read_bytes()
    require(hash_bytes(data) == expected_hash, f"mismatched bytes for {filename}")
    return data


def below(root, child):
    directory = (root / child).resolve()
    require(
        directory.is_relative_to(root.resolve()),
        "observations must be under the run directory",
    )
    return directory


def validate_live(settings):
    live = settings["live"]
    for field in ("writer_model", "writer_provider", "editor_judge_model"):
        require(
            isinstance(live[field], str) and live[field].strip(),
            f"missing pinned {field}",
        )
    options = live["writer_request_options"]
    if settings.get("writer_spec") == f"ollama:{ollama.MODEL}":
        require(
            live["writer_model"] == ollama.MODEL
            and live["writer_provider"] == ollama.PROVIDER
            and type(live["writer_model_created"]) is int
            and live["writer_model_created"] > 0
            and options == ollama.REQUEST_OPTIONS,
            "freeze the hosted Ollama writer and its observed model revision",
        )
    else:
        require(
            set(options) == {"provider", "reasoning", "response_format"},
            "freeze the actual writer request options",
        )
        require(
            options["provider"]["allow_fallbacks"] is False
            and len(options["provider"]["only"]) == 1,
            "freeze exactly one provider route with fallback disabled",
        )
    for arm in ("frozen_editor", "proposed_editor"):
        identity = live["editors"][arm]
        require(
            all(
                hash_field(identity[key]) for key in ("binary_sha256", "policy_sha256")
            ),
            f"freeze the binary and policy hashes for {arm}",
        )
    window = live["window"]
    opened, closed = timestamp(window["opens_at"]), timestamp(window["closes_at"])
    limit = window["max_pair_seconds"]
    require(
        opened < closed
        and type(limit) in (int, float)
        and math.isfinite(limit)
        and 0 < limit,
        "freeze a positive matched generation window",
    )
    return opened, closed, limit


def writer_user_message(case):
    text = (
        "Edit the enclosed text to remove contextual style defects.\n\n"
        "SENTENCE CHECK: Check every source sentence for retained meaning. "
        "Return the full text, with unchanged "
        "wording wherever acceptable. The JSON string following this instruction "
        "is the source to edit.\n" + json.dumps(case["source"], ensure_ascii=False)
    )
    terms = case["allowed_terms"]
    if terms:
        text += (
            "\n\nPreserve these literal technical terms in their intended sense: "
            + json.dumps(terms, ensure_ascii=False)
        )
    return text


def observe(root, row, case, settings, observation):
    directory = below(root, row["recording_dir"])
    scope = read_json(directory / "reference-study-observation.json")
    require(
        scope == {"transport": "openrouter_forwarded", "observation": observation},
        "capture does not belong to this frozen attempt",
    )
    opened, closed, _ = validate_live(settings)
    reservations = {
        path.name.removesuffix("-reservation.json")
        for path in directory.glob("*-reservation.json")
    }
    settled = {
        path.name.removesuffix("-settled.json")
        for path in directory.glob("*-settled.json")
    }
    require(
        reservations
        and settled == reservations
        and not list(directory.glob("*-uncertain.json")),
        "missing or unsettled provider calls",
    )
    locals_dir = directory / "local"
    local_posts = {}
    for path in sorted(locals_dir.glob("*-request.json")):
        request = read_json(path)
        if request["method"] == "POST":
            stem = path.name.removesuffix("-request.json")
            raw = checked_file(
                locals_dir, f"{stem}-request.bin", request["request_sha256"]
            )
            require(
                request["transport"] == "forwarded_study",
                "found fixture traffic in a live capture",
            )
            local_posts.setdefault(request["request_sha256"], []).append(
                (request["path"], raw)
            )
    calls = [
        observed_call(directory, stem, settings, local_posts)
        for stem in sorted(settled)
    ]
    require(
        not any(local_posts.values()), "recorded POSTs were not completely reconciled"
    )
    start = min(call["start"] for call in calls)
    end = max(call["end"] for call in calls)
    require(
        opened <= start <= end <= closed,
        "provider calls fall outside the frozen window",
    )
    writers = [call for call in calls if call["kind"] == "writer"]
    judges = [call for call in calls if call["kind"] == "judge"]
    if row["arm"] == "writer_only":
        require(
            len(writers) == 1 and not judges,
            "writer-only requires one observed writer completion",
        )
        observe_writer_only(writers[0], row, case, settings)
    else:
        require(judges, "editor attempt has no observed judge calls")
        start, end = observe_editor(
            root, row, case, settings, observation, start, end, writers, judges
        )
        require(
            opened <= start <= end <= closed,
            "editor run falls outside the frozen window",
        )
    ids = [call["generation_id"] for call in calls]
    require(
        len(set(ids)) == len(ids), "a provider generation ID appeared more than once"
    )
    return (
        start,
        end,
        [
            {
                field: call[field]
                for field in (
                    "kind",
                    "model",
                    "provider",
                    "cost_usd",
                    "generation_id",
                    "questions",
                )
            }
            for call in calls
        ],
    )


def observed_call(directory, stem, settings, local_posts):
    reservation = read_json(directory / f"{stem}-reservation.json")
    receipt = read_json(directory / f"{stem}-settled.json")
    payload = json.loads(
        checked_file(
            directory, f"{stem}-upstream-request.bin", reservation["upstream_sha256"]
        )
    )
    reply = checked_file(
        directory, f"{stem}-upstream-response.bin", receipt["response_sha256"]
    )
    incoming = local_posts.get(reservation["incoming_sha256"], [])
    require(incoming, "no recorded client request for reservation")
    endpoint, original = incoming.pop(0)
    require(reservation["endpoint"] == endpoint, "client route and reservation differ")
    start, end = timestamp(reservation["started_at"]), timestamp(receipt["ended_at"])
    require(start <= end, "provider call ended before it started")
    model = payload["model"]
    live = settings["live"]
    if endpoint == CHAT:
        require(model == settings["writer"], "unexpected chat model in this attempt")
        require(
            all(
                payload[field] == value
                for field, value in live["writer_request_options"].items()
            )
            and payload["temperature"] == settings["temperature"]
            and payload["max_tokens"] == settings["max_tokens"],
            "captured writer settings differ from frozen settings",
        )
        if settings.get("writer_spec") == f"ollama:{ollama.MODEL}":
            require(
                reservation["backend"] == "ollama_cloud"
                and not any(
                    field in payload
                    for field in ("provider", "reasoning", "response_format")
                ),
                "observed writer did not use the frozen Ollama Cloud protocol",
            )
            revisions = [
                ollama.version(
                    checked_file(
                        directory,
                        f"{stem}-model-{side}.bin",
                        receipt[f"model_{side}_sha256"],
                    )
                )
                for side in ("before", "after")
            ]
            generation_id, prompt, completion, cents = ollama.usage(
                reply, receipt["content_type"]
            )
            require(
                revisions == [live["writer_model_created"]] * 2
                and receipt["model_created"] == live["writer_model_created"]
                and (receipt["served_model"], receipt["provider"])
                == (ollama.MODEL, ollama.PROVIDER)
                and (
                    receipt["generation_id"],
                    receipt["prompt_tokens"],
                    receipt["completion_tokens"],
                    float(receipt["cost_usd"]),
                )
                == (generation_id, prompt, completion, float(cents)),
                "Ollama Cloud revision or observed usage drifted",
            )
        else:
            require(
                reservation["backend"] == "openrouter",
                "observed writer used a different host",
            )
            metadata = json.loads(
                checked_file(
                    directory,
                    f"{stem}-generation-metadata.bin",
                    receipt["generation_metadata_sha256"],
                )
            )["data"]
            require(
                (
                    metadata["model"],
                    metadata["provider_name"],
                    float(metadata["total_cost"]),
                )
                == (
                    live["writer_model"],
                    live["writer_provider"],
                    float(receipt["cost_usd"]),
                ),
                "observed writer model, provider or cost mismatch",
            )
            require(
                (receipt["served_model"], receipt["provider"])
                == (metadata["model"], metadata["provider_name"]),
                "writer receipt and provider generation metadata differ",
            )
            require(
                metadata["id"] == receipt["generation_id"],
                "writer receipt and provider generation IDs differ",
            )
        require(
            payload["messages"] == json.loads(original)["messages"],
            "recorder changed delivered writer prompts",
        )
        kind = "writer"
    else:
        require(
            reservation["backend"] == "openrouter"
            and endpoint == DECISION
            and model == settings["editor_judge"],
            "unexpected editor judge route or requested model",
        )
        observed = json.loads(reply)
        require(
            observed["model"] == live["editor_judge_model"] == receipt["served_model"]
            and observed["id"] == receipt["generation_id"]
            and float(observed["usage"]["cost"]) == float(receipt["cost_usd"]),
            "observed editor judge model, ID or cost mismatch",
        )
        kind = "judge"
    generation_id = receipt["generation_id"]
    require(
        isinstance(generation_id, str) and bool(generation_id),
        "provider generation ID unavailable",
    )
    return {
        "kind": kind,
        "model": receipt["served_model"],
        "provider": receipt["provider"],
        "cost_usd": float(receipt["cost_usd"]),
        "cost_kind": receipt.get("cost_kind", "provider_reported"),
        "questions": len(payload["questions"]) if kind == "judge" else 0,
        "start": start,
        "end": end,
        "generation_id": generation_id,
        "request": payload,
        "original": json.loads(original),
        "reply": reply,
        "content_type": receipt["content_type"],
    }


def observe_writer_only(call, row, case, settings):
    messages = call["request"]["messages"]
    require(
        len(messages) == 2
        and messages[0]["role"] == "system"
        and messages[1]["role"] == "user"
        and hash_bytes(messages[0]["content"].encode())
        == settings["writer_system_sha256"]
        and messages[1]["content"] == writer_user_message(case)
        and messages == call["original"]["messages"],
        "writer-only messages differ from the frozen source or prompt",
    )
    if settings.get("writer_spec") == f"ollama:{ollama.MODEL}":
        chunks = ollama.chat_chunks(call["reply"])
        choices = [choice for chunk in chunks for choice in chunk.get("choices", [])]
        require(
            choices and all(choice["index"] == 0 for choice in choices),
            "writer-only stream does not identify one captured completion",
        )
        content = "".join(choice["delta"].get("content") or "" for choice in choices)
    else:
        require(
            call["content_type"] == "application/json",
            "writer-only expects a single JSON completion",
        )
        response = json.loads(call["reply"])
        require(
            response["id"] == call["generation_id"] and len(response["choices"]) == 1,
            "writer-only response does not identify one captured completion",
        )
        content = response["choices"][0]["message"]["content"]
    candidate = json.loads(content)["text"]
    require(
        candidate == row["output"],
        "writer-only outcome differs from provider response bytes",
    )


def observe_editor(root, row, case, settings, observation, start, end, writers, judges):
    directory = below(root, row["editor_dir"])
    terminal = read_json(directory / "reference-study-terminal.json")
    final_failure = False
    if terminal["terminal_status"] == "stopped":
        assessment = read_json(directory / "evaluation.json")
        final_failure = assessment["returned_text"]["status"] == "FAIL"
    require(
        terminal["observation"] == observation
        and (terminal["terminal_status"] == "done" or final_failure)
        and terminal["error"] is None,
        "editor terminal record belongs to another or incomplete attempt",
    )
    expected = settings["live"]["editors"][row["arm"]]
    require(
        all(terminal[field] == value for field, value in expected.items()),
        "editor binary or policy differs from the freeze",
    )
    fields = (
        "writer_spec",
        "max_tokens",
        "profile",
        "editor_judge",
        "temperature",
        "max_rounds",
        "editor_budget_usd",
    )
    effective = {field: settings[field] for field in fields}
    effective["allowed_terms"] = case["allowed_terms"]
    require(
        terminal["settings"] == effective,
        "editor configuration differs from the freeze",
    )
    source = checked_file(directory, "input.txt", terminal["source_sha256"])
    output = checked_file(directory, "best.txt", terminal["output_sha256"])
    require(
        source.decode() == case["source"] and output.decode() == row["output"],
        "editor input or output differs from the captured attempt",
    )
    require(
        terminal["writer_calls"] == len(writers),
        "native writer count differs from captured requests",
    )
    native_requests = [
        read_json(path) for path in (directory / "requests").glob("*-request.json")
    ]

    def judge_contents(request):
        return json.dumps(
            {field: request[field] for field in ("model", "state", "questions")},
            sort_keys=True,
        )

    require(
        Counter(map(judge_contents, native_requests))
        == Counter(judge_contents(call["request"]) for call in judges),
        "a native judge request body differs from captured traffic",
    )
    native_ids = Counter(
        read_json(path)["id"]
        for path in (directory / "requests").glob("*-response.json")
    )
    require(
        len(native_requests) == len(judges)
        and native_ids == Counter(call["generation_id"] for call in judges),
        "native judge requests or responses differ from captured traffic",
    )
    if not writers:
        require(
            (terminal["accepted"] is True or final_failure) and source == output,
            "writer-less editor attempt did not return a verified source no-op",
        )
    adapter_start, adapter_end = (
        timestamp(terminal["started_at"]),
        timestamp(terminal["ended_at"]),
    )
    require(
        adapter_start <= start <= end <= adapter_end,
        "provider calls fall outside the native attempt",
    )
    return adapter_start, adapter_end
