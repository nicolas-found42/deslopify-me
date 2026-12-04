"""Run a capped loopback forwarding recorder with an approved dedicated key."""

import argparse
import json
import os
import sys
import time
from decimal import Decimal, InvalidOperation
from hashlib import sha256
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener
from uuid import uuid4

import reference_study_jev as jev
import reference_study_ollama as ollama
from reference_study import canonical, load, save
from reference_study_evidence import hash_field, now
from reference_study_recorder import Recorder

CHAT = "/v1/chat/completions"
DECISION = "/v1/systemone"
ORIGIN = "https://openrouter.ai/api"
MAX_RESPONSE = 8_000_000
HARD_CAP_USD = Decimal(5)


def dollars(value):
    amount = Decimal(str(value))
    if not amount.is_finite() or amount < 0:
        raise ValueError("Cost must be finite and nonnegative")
    return amount


def error(status, message):
    return status, "application/json", canonical({"error": {"message": message}})


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *_args, **_kwargs):
        return None


def sender(key, origin=ORIGIN):
    opener = build_opener(ProxyHandler({}), NoRedirect())

    def request(method, path, body=None):
        headers = {"Authorization": f"Bearer {key}", "Accept-Encoding": "identity"}
        if body is not None:
            headers["Content-Type"] = "application/json"
        outgoing = Request(origin + path, data=body, headers=headers, method=method)
        try:
            response = opener.open(outgoing, timeout=45)
        except HTTPError as err:
            response = err
        with response:
            data = response.read(MAX_RESPONSE + 1)
            if len(data) > MAX_RESPONSE:
                raise ValueError("Provider response exceeds recorder bound")
            return response.status, response.headers.get_content_type(), data

    return request


class CappedForwarder:
    """Serialize reservations, forward pinned requests, and stop on uncertain billing."""

    def __init__(self, root, config, send, ollama_send=None):
        self.root = root
        self.routes = config["routes"]
        self.send = send
        self.ollama_send = ollama_send
        self.ollama = config.get("ollama")
        self.ollama_cap = dollars(self.ollama["cap_usd"]) if self.ollama else Decimal(0)
        self.observation = config.get("observation")
        if self.ollama and (
            not 0 < self.ollama_cap or not ollama_send or not self.observation
        ):
            raise ValueError(
                "Ollama Cloud requires a separate approved allocation, shared ledger and study scope"
            )
        self.cap = dollars(config["cap_usd"])
        if not 0 < self.cap <= HARD_CAP_USD:
            raise ValueError("Use a dedicated study cap greater than $0 and at most $5")
        self.router_cap = self.cap - self.ollama_cap
        if self.router_cap <= 0:
            raise ValueError(
                "Reserve separate positive allocations within the combined cap"
            )
        self.spent = Decimal(0)
        self.sequence = 0
        self.stopped = False
        self.jev = None
        if local := config.get("local_jev"):
            if (
                set(self.routes) - {jev.MODEL, ollama.MODEL}
                or self.routes[jev.MODEL]["path"] != DECISION
                or self.routes[jev.MODEL].get("served_model", jev.MODEL)
                not in jev.SERVED_IDS
                or not self.observation
                or dollars(local["cap_usd"]) > self.router_cap
            ):
                raise ValueError(
                    "Local caps allow only the pinned Jev and Ollama writer routes"
                )
            self.jev = jev.ReservationLedger(
                local["ledger"],
                self.observation["manifest_sha256"],
                dollars(local["cap_usd"]),
            )
        else:
            self.verify_key()

    def verify_key(self):
        status, _, raw = self.send("GET", "/v1/key")
        if status != 200:
            raise ValueError("Could not verify provider-side key limit")
        key = json.loads(raw)["data"]
        limit = dollars(key["limit"])
        remaining = dollars(key["limit_remaining"])
        if (
            not 0 < remaining <= limit <= self.router_cap
            or key["limit_reset"] is not None
            or key["include_byok_in_limit"] is not True
            or key.get("is_management_key") is True
            or key.get("is_provisioning_key") is True
        ):
            raise ValueError(
                "Use a dedicated non-resetting provider key capped at or below the study limit"
            )
        self.remaining = remaining

    def prepare(self, path, raw):
        value = json.loads(raw)
        route = self.routes.get(value.get("model"), {})
        if self.jev and value.get("model") == jev.MODEL and path == DECISION:
            return jev.MODEL, raw, jev.estimate(raw, value), route
        if self.jev and (
            value.get("model") != ollama.MODEL or route.get("backend") != "ollama_cloud"
        ):
            raise ValueError("This pilot does not forward any OpenRouter chat model")
        if (
            path not in {CHAT, DECISION}
            or route.get("path") != path
            or route.get("backend") == "ollama_cloud"
            and path != CHAT
        ):
            raise ValueError("Request model or endpoint is outside frozen routes")
        if path == CHAT:
            allowed = {
                "model",
                "messages",
                "max_tokens",
                "temperature",
                "response_format",
                "stream",
                "stream_options",
                "provider",
                "reasoning",
                "reasoning_effort",
            }
            if set(value) - allowed or any(
                set(message) != {"role", "content"}
                or not isinstance(message["content"], str)
                for message in value["messages"]
            ):
                raise ValueError(
                    "The study admits text-only chat without tools or alternate models"
                )
            completion = value["max_tokens"]
            if type(completion) is not int or not 0 < completion <= route["max_tokens"]:
                raise ValueError("Request exceeds the frozen completion cap")
            if route.get("backend") == "ollama_cloud":
                if (
                    not self.ollama
                    or value["model"] != ollama.MODEL
                    or completion != 4000
                ):
                    raise ValueError(
                        "Ollama Cloud writer must use GPT-OSS 120B and the native token cap"
                    )
                for field in ("provider", "response_format", "reasoning"):
                    value.pop(field, None)
                value.update(ollama.REQUEST_OPTIONS)
                return (
                    value["model"],
                    canonical(value),
                    (
                        ollama.CONTEXT * ollama.INPUT_PRICE
                        + completion * ollama.OUTPUT_PRICE
                    )
                    / Decimal(1_000_000),
                    route,
                )
            value["provider"] = {
                "only": [route["provider_slug"]],
                "allow_fallbacks": False,
                "require_parameters": True,
                "max_price": {
                    "prompt": route["prompt_usd_per_million"],
                    "completion": route["completion_usd_per_million"],
                },
            }
            value["reasoning"] = route["reasoning"]
            value["usage"] = {"include": True}
        else:
            completion = 0
        outgoing = canonical(value)
        # A conservative envelope for textual input using a byte per token and
        # fixed allowance for provider formatting. The upstream key cap is
        # separately required because billed input may include unseen overhead.
        additional_tokens = route["additional_input_tokens"]
        if type(additional_tokens) is not int or additional_tokens < 0:
            raise ValueError("Invalid reservation allowance")
        input_budget = len(outgoing) + additional_tokens
        unit = Decimal(1_000_000)
        reserve = (
            input_budget * dollars(route["prompt_usd_per_million"])
            + completion * dollars(route["completion_usd_per_million"])
        ) / unit
        return value["model"], outgoing, reserve, route

    def __call__(self, method, path, raw):
        if self.stopped:
            return error(402, "Recorder stopped for billing reconciliation")
        if method == "GET" and path == "/v1/models":
            if self.jev:
                return (
                    self.ollama_send(method, path)
                    if self.ollama
                    else (200, "application/json", b'{"data":[]}')
                )
            return self.send(method, path)
        if method != "POST":
            return error(405, "Endpoint is outside the frozen study")
        try:
            model, outgoing, reserve, route = self.prepare(path, raw)
        except (KeyError, TypeError, ValueError, InvalidOperation):
            return error(400, "Request does not match the frozen study routes")
        use_ollama = route.get("backend") == "ollama_cloud"
        local_decision = self.jev is not None and path == DECISION
        if (
            not use_ollama
            and not local_decision
            and (reserve <= 0 or self.spent + reserve > self.remaining)
        ):
            self.stopped = True
            return error(402, "Request would exceed the study reservation cap")
        self.sequence += 1
        stem = f"{self.sequence:05}"
        self.root.joinpath(f"{stem}-upstream-request.bin").write_bytes(outgoing)
        save(
            self.root / f"{stem}-reservation.json",
            {
                "requested_model": model,
                "endpoint": path,
                "backend": "ollama_cloud" if use_ollama else "openrouter",
                "started_at": now(),
                "reserved_usd": str(reserve),
                "incoming_sha256": sha256(raw).hexdigest(),
                "upstream_sha256": sha256(outgoing).hexdigest(),
            },
        )
        started = time.monotonic()
        decision_id = str(uuid4()) if local_decision else None
        decision_reserved = False
        try:
            if use_ollama:
                revision_before = ollama.metadata(self.ollama_send)
                if not ollama.reserve(
                    self.ollama["ledger"],
                    self.observation["manifest_sha256"],
                    self.ollama_cap,
                    reserve,
                ):
                    self.stopped = True
                    return error(
                        402, "Ollama Cloud request would exceed shared reservation cap"
                    )
                status, content_type, reply = self.ollama_send(method, path, outgoing)
            else:
                if local_decision:
                    decision_reserved = self.jev.record(
                        "reserved", decision_id, reserve
                    )
                    if not decision_reserved:
                        self.stopped = True
                        return error(
                            402, "Jev request would exceed the shared reservation cap"
                        )
                status, content_type, reply = self.send(method, path, outgoing)
            latency = time.monotonic() - started
            self.root.joinpath(f"{stem}-upstream-response.bin").write_bytes(reply)
            if status != 200:
                raise ValueError("Provider did not complete the reserved call")
            receipt = (
                self.ollama_receipt(content_type, reply, stem, revision_before)
                if use_ollama
                else self.receipt(path, content_type, reply, route, stem)
            )
            if receipt["served_model"] != route.get("served_model", model):
                raise ValueError("Served model differs from frozen configuration")
            cost = dollars(receipt["cost_usd"])
            if reserve < cost:
                raise ValueError("Metered usage exceeded the request reservation")
            if local_decision:
                jev.check_reply(
                    reply, json.loads(outgoing), route.get("served_model", model)
                )
                self.jev.record("settled", decision_id, cost)
                decision_reserved = False
            elif not use_ollama:
                self.spent += cost
            save(
                self.root / f"{stem}-settled.json",
                dict(
                    receipt,
                    seconds=latency,
                    ended_at=now(),
                    content_type=content_type,
                    response_sha256=sha256(reply).hexdigest(),
                    cumulative_usd=str(self.spent),
                ),
            )
            return status, content_type, reply
        except (OSError, KeyError, TypeError, ValueError, InvalidOperation):
            self.stopped = True
            if decision_reserved:
                self.jev.record("blocked", decision_id, reserve)
            save(
                self.root / f"{stem}-uncertain.json",
                {"reason": "Reconcile the reserved provider call before continuing"},
            )
            return error(
                502, "Provider billing or served route is uncertain; recorder stopped"
            )

    def ollama_receipt(self, content_type, raw, stem, before):
        after = ollama.metadata(self.ollama_send)
        if ollama.version(before) != ollama.version(after):
            raise ValueError("Ollama Cloud model metadata changed during generation")
        self.root.joinpath(f"{stem}-model-before.bin").write_bytes(before)
        self.root.joinpath(f"{stem}-model-after.bin").write_bytes(after)
        generation_id, prompt, completion, cost = ollama.usage(raw, content_type)
        return {
            "served_model": ollama.MODEL,
            "provider": ollama.PROVIDER,
            "generation_id": generation_id,
            "cost_usd": str(cost),
            "cost_kind": "uncached_token_price_upper_bound",
            "prompt_tokens": prompt,
            "completion_tokens": completion,
            "model_before_sha256": sha256(before).hexdigest(),
            "model_after_sha256": sha256(after).hexdigest(),
            "model_created": ollama.version(before),
        }

    def receipt(self, path, content_type, raw, route, stem):
        if content_type == "text/event-stream":
            data = [
                json.loads(line[6:])
                for line in raw.decode().splitlines()
                if line.startswith("data: {")
            ]
        else:
            data = [json.loads(raw)]
        if path == DECISION:
            return {
                "served_model": data[-1]["model"],
                "provider": "TypeSafe",
                "cost_usd": str(dollars(data[-1]["usage"]["cost"])),
                "generation_id": data[-1].get("id"),
            }
        generation_id = next((row["id"] for row in data if row.get("id")), None)
        streamed_cost = next(
            (
                row["usage"]["cost"]
                for row in reversed(data)
                if row.get("usage") and "cost" in row["usage"]
            ),
            None,
        )
        if not generation_id:
            raise ValueError("Generation receipt lacks an ID")
        status, _, metadata = self.send(
            "GET", "/v1/generation?" + urlencode({"id": generation_id})
        )
        if status != 200:
            raise ValueError("Could not retrieve generation routing metadata")
        self.root.joinpath(f"{stem}-generation-metadata.bin").write_bytes(metadata)
        served = json.loads(metadata)["data"]
        if served["provider_name"] != route["provider_name"]:
            raise ValueError("Served provider differs from the frozen route")
        if streamed_cost is None or dollars(streamed_cost) != dollars(
            served["total_cost"]
        ):
            raise ValueError("Reported usage and generation record differ")
        return {
            "served_model": served["model"],
            "provider": served["provider_name"],
            "cost_usd": str(dollars(served["total_cost"])),
            "generation_id": generation_id,
            "streamed_cost_usd": str(dollars(streamed_cost)),
            "generation_metadata_sha256": sha256(metadata).hexdigest(),
        }


def cli():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--forward-approved-study", action="store_true", required=True)
    parser.add_argument("config", type=Path)
    parser.add_argument("recordings", type=Path)
    args = parser.parse_args()
    key = os.environ.get("OPENROUTER_STUDY_KEY")
    if not key:
        parser.error("Set only the approved dedicated OPENROUTER_STUDY_KEY")
    config = load(args.config)
    observation = config["observation"]
    if (
        set(observation) != {"manifest_sha256", "case_id", "replicate", "arm"}
        or not hash_field(observation["manifest_sha256"])
        or not observation["case_id"]
        or type(observation["replicate"]) is not int
        or observation["replicate"] < 1
        or observation["arm"]
        not in {"writer_only", "frozen_editor", "proposed_editor", "external_judge"}
    ):
        parser.error(
            "Use one manifest-bound study observation per distinct recorder directory"
        )
    args.recordings.mkdir(mode=0o700)
    ollama_key = os.environ.get("OLLAMA_CLOUD_API_KEY") or os.environ.get(
        "OLLAMA_API_KEY"
    )
    metered = CappedForwarder(
        args.recordings,
        config,
        sender(key),
        sender(ollama_key, ollama.HOST) if ollama_key else None,
    )
    save(
        args.recordings / "reference-study-observation.json",
        {
            "transport": "openrouter_forwarded",
            "observation": observation,
        },
    )
    with Recorder(args.recordings / "local", metered, "forwarded_study") as server:
        print(server.url, flush=True)
        server.serve_forever()


if __name__ == "__main__":
    try:
        cli()
    except (OSError, KeyError, TypeError, ValueError, InvalidOperation) as exc:
        sys.exit(f"Recorder stopped: {exc}")
