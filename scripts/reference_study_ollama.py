"""Ollama Cloud's fixed writer route and durable reservation ledger."""

import fcntl
import json
import os
from decimal import Decimal
from pathlib import Path
from urllib.parse import quote

MODEL = "gpt-oss:120b"
PROVIDER = "Ollama Cloud"
HOST = "https://ollama.com"
MODEL_PATH = "/v1/models/" + quote(MODEL, safe="")
INPUT_PRICE = Decimal("0.15")
OUTPUT_PRICE = Decimal("0.60")
# Reserve the whole published model context pessimistically at uncached rates.
CONTEXT = 131_072
REQUEST_OPTIONS = {
    "reasoning_effort": "low",
    "stream": True,
    "stream_options": {"include_usage": True},
}


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def chat_chunks(raw):
    lines = raw.decode().splitlines()
    require(
        any(
            line.startswith("data:") and line[5:].strip() == "[DONE]" for line in lines
        ),
        "stream did not record its terminal marker",
    )
    return [
        json.loads(line[5:])
        for line in lines
        if line.startswith("data:") and line[5:].lstrip().startswith("{")
    ]


def reserve(path, manifest, cap, amount):
    """Append before forwarding. Never recycle reservations, including failed calls."""
    with open(
        Path(path),
        "a+",
        encoding="utf-8",
        opener=lambda name, flags: os.open(name, flags, 0o600),
    ) as ledger:
        fcntl.flock(ledger.fileno(), fcntl.LOCK_EX)
        ledger.seek(0)
        entries = [json.loads(line) for line in ledger]
        if any(
            entry["manifest_sha256"] != manifest or Decimal(entry["cap_usd"]) != cap
            for entry in entries
        ):
            raise ValueError("Ollama ledger belongs to another manifest or allocation")
        total = sum((Decimal(entry["reserved_usd"]) for entry in entries), Decimal(0))
        if total + amount > cap:
            return False
        ledger.write(
            json.dumps(
                {
                    "manifest_sha256": manifest,
                    "cap_usd": str(cap),
                    "reserved_usd": str(amount),
                }
            )
            + "\n"
        )
        ledger.flush()
        os.fsync(ledger.fileno())
        return True


def metadata(send):
    status, _, raw = send("GET", MODEL_PATH)
    if status != 200:
        raise ValueError("Ollama Cloud did not supply version metadata")
    version(raw)
    return raw


def version(raw):
    document = json.loads(raw)
    require(
        document["id"] == MODEL
        and type(document["created"]) is int
        and document["created"] > 0,
        "Ollama Cloud model revision marker is unavailable",
    )
    return document["created"]


def usage(raw, content_type):
    require(
        content_type == "text/event-stream",
        "Ollama Cloud writer requires the pinned streaming protocol",
    )
    chunks = chat_chunks(raw)
    ids = {chunk["id"] for chunk in chunks if chunk.get("id")}
    models = {chunk["model"] for chunk in chunks if chunk.get("model")}
    usage_rows = [chunk["usage"] for chunk in chunks if chunk.get("usage")]
    require(
        len(ids) == 1 and models == {MODEL} and len(usage_rows) == 1,
        "Ollama Cloud response lacks a consistent model, generation ID or token usage",
    )
    billing = usage_rows[0]
    prompt = billing["prompt_tokens"]
    completion = billing["completion_tokens"]
    require(
        type(prompt) is int
        and type(completion) is int
        and min(prompt, completion) >= 0,
        "Ollama Cloud omitted usable token counts",
    )
    charge = (prompt * INPUT_PRICE + completion * OUTPUT_PRICE) / Decimal(1_000_000)
    return ids.pop(), prompt, completion, charge
