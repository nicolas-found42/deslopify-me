"""Pinned Jev-only relay budget for the model-only pilot."""

import fcntl
import json
import os
from decimal import Decimal
from pathlib import Path

MODEL = "typesafe/jev-1.14-20261014"
SERVED_IDS = frozenset({MODEL, "typesafe/jev-1.14"})
CONTEXT = 262_144
PRICE = Decimal("0.042")
PER_QUESTION = CONTEXT * PRICE / Decimal(1_000_000)
MAX_PACKET_BYTES = 60_000
MAX_QUESTIONS = 64


def text_only(state):
    match state:
        case dict():
            return not ({"image", "image_url", "audio", "file"} & state.keys()) and all(
                text_only(value) for value in state.values()
            )
        case list():
            return all(map(text_only, state))
        case _:
            return True


def estimate(raw, request):
    if (
        len(raw) > MAX_PACKET_BYTES
        or set(request) != {"state", "model", "questions"}
        or request["model"] != MODEL
        or not isinstance(request["questions"], dict)
        or not 1 <= len(request["questions"]) <= MAX_QUESTIONS
        or any(
            not isinstance(question, dict)
            or question.get("type") not in {"noul", "score", "choice"}
            for question in request["questions"].values()
        )
    ):
        raise ValueError(
            "Only bounded text-only typed calls to the pinned Jev model are permitted"
        )
    # Duplicate charging of the same state for every typed question still fits
    # this envelope. The transport accepts no image/URL payload modes.
    if not isinstance(request["state"], (dict, str)) or not text_only(request["state"]):
        raise ValueError("Invalid Jev state shape")
    return PER_QUESTION * len(request["questions"])


def check_reply(reply, request, model):
    response = json.loads(reply)
    usage = response["usage"]
    tokens = usage["input_tokens"]
    cost = Decimal(str(usage["cost"]))
    if (
        response["model"] != model
        or not response["id"]
        or set(response["answers"]) != set(request["questions"])
        or type(tokens) is not int
        or not 0 <= tokens <= CONTEXT * len(request["questions"])
        or cost != tokens * PRICE / Decimal(1_000_000)
    ):
        raise ValueError(
            "Jev pricing, token usage, response identity or answer set could not be reconciled"
        )
    return cost


class ReservationLedger:
    def __init__(self, path, manifest, cap):
        self.path = Path(path)
        self.manifest = manifest
        self.cap = cap
        if not self.path.is_absolute() or not manifest or cap <= 0:
            raise ValueError(
                "Use one positive manifest-bound Jev reservation ledger at an absolute path"
            )

    def record(self, kind, attempt, amount):
        if kind not in {"reserved", "settled", "blocked"}:
            raise ValueError("Unknown Jev ledger operation")
        with open(
            self.path,
            "a+",
            encoding="utf-8",
            opener=lambda name, flags: os.open(name, flags, 0o600),
        ) as ledger:
            fcntl.flock(ledger.fileno(), fcntl.LOCK_EX)
            ledger.seek(0)
            active = {}
            blocked = False
            for line in ledger:
                row = json.loads(line)
                if (
                    row["manifest_sha256"] != self.manifest
                    or Decimal(row["cap_usd"]) != self.cap
                ):
                    raise ValueError(
                        "Jev ledger belongs to another manifest or allocation"
                    )
                if row["event"] == "blocked":
                    blocked = True
                else:
                    active[row["attempt"]] = Decimal(row["amount_usd"])
            if kind == "reserved" and (
                blocked or attempt in active or sum(active.values()) + amount > self.cap
            ):
                return False
            if kind != "reserved" and (
                attempt not in active or not 0 <= amount <= active[attempt]
            ):
                raise ValueError(
                    "Cannot reconcile an unknown or exceeded Jev reservation"
                )
            ledger.write(
                json.dumps(
                    {
                        "manifest_sha256": self.manifest,
                        "cap_usd": str(self.cap),
                        "event": kind,
                        "attempt": attempt,
                        "amount_usd": str(amount),
                    }
                )
                + "\n"
            )
            ledger.flush()
            os.fsync(ledger.fileno())
        return True
