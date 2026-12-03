"""The LLM providers a writer can run on: where each key lives, where to reach it, which models it lists and what a token costs.

A team member is written `provider:model` (`groq:openai/gpt-oss-20b`). A bare id with no known provider prefix is an OpenRouter model, so
`--writers deepseek/deepseek-v4-flash` and old saved runs keep working. This module only holds data and does the model listing. It never
reads or prints a key's value except to send it to its own provider.

Billing, because the budget stop depends on it:
    reported  the provider returns the dollar cost with every reply (OpenRouter)
    metered   tokens x a per-million-token price. The price comes from the provider's own listing (Groq, OpenRouter) or from PRICES below.
              A model with no known price cannot be added until the user sets one or says its spend is not counted.
    flat      a subscription or plan with no per-token price (Ollama Cloud, Z.ai Coding Plan): $0 per call, shown as "plan".
"""

from __future__ import annotations

import json
import os
import re
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass

OPENROUTER = "openrouter"
DEFAULT_PROVIDER = OPENROUTER
LIST_TTL = 600  # seconds a model listing is reused


@dataclass(frozen=True)
class Provider:
    id: str
    label: str
    env: tuple[
        str, ...
    ]  # environment variables that may hold the key, first one set wins
    base_url: str  # OpenAI-compatible chat endpoint
    models_url: str
    billing: str  # reported | metered | flat
    concurrency: int | None = (
        None  # default cap on simultaneous calls to one model of this provider
    )
    note: str = ""
    session_header: str | None = (
        None  # a header the provider wants with one stable ID per writer, for routing and prompt caching
    )

    def key(self) -> str | None:
        for name in self.env:
            value = os.environ.get(name, "").strip()
            if value:
                return value
        return None

    @property
    def env_hint(self) -> str:
        return self.env[0]


PROVIDERS: dict[str, Provider] = {
    p.id: p
    for p in (
        Provider(
            "openrouter",
            "OpenRouter",
            ("OPENROUTER_API_KEY",),
            "https://openrouter.ai/api/v1",
            "https://openrouter.ai/api/v1/models",
            "reported",
            note="also hosts the Jev judge",
        ),
        Provider(
            "groq",
            "Groq",
            ("GROQ_API_KEY",),
            "https://api.groq.com/openai/v1",
            "https://api.groq.com/openai/v1/models",
            "metered",
            4,
        ),
        Provider(
            "zai",
            "Z.ai",
            ("ZAI_API_KEY",),
            "https://api.z.ai/api/paas/v4",
            "https://api.z.ai/api/paas/v4/models",
            "metered",
            3,
            note="pay-as-you-go API; needs a balance",
        ),
        Provider(
            "zai-coding",
            "Z.ai Coding Plan",
            ("ZAI_API_KEY",),
            "https://api.z.ai/api/coding/paas/v4",
            "https://api.z.ai/api/coding/paas/v4/models",
            "flat",
            2,
            note="subscription; Z.ai licenses it for coding tools, so check its terms before using it for other work",
        ),
        Provider(
            "ollama",
            "Ollama Cloud",
            ("OLLAMA_CLOUD_API_KEY", "OLLAMA_API_KEY"),
            "https://ollama.com/v1",
            "https://ollama.com/v1/models",
            "flat",
            2,
        ),
        Provider(
            "meta",
            "Meta Model API",
            ("META_MUSE_API_KEY", "MODEL_API_KEY"),
            "https://api.meta.ai/v1",
            "https://api.meta.ai/v1/models",
            "metered",
            4,
        ),
        Provider(
            "opencode-go",
            "OpenCode Go",
            ("OPENCODE_API_KEY",),
            "https://opencode.ai/inference/go/openai/v1",
            "https://opencode.ai/inference/go/openai/v1/models",
            "flat",
            4,
            session_header="x-opencode-session",
            note="subscription with 5-hour, weekly and monthly usage limits; each writer sends its own stable session ID",
        ),
    )
}

# $ per million tokens (input, output) for providers whose listing carries no price. Checked 2026-11-30 against
# https://docs.z.ai/guides/overview/pricing and https://dev.meta.ai/docs/pricing-rate-limits. A model missing here has no known price.
PRICES: dict[tuple[str, str], tuple[float, float]] = {
    ("zai", "glm-4.5"): (0.6, 2.2),
    ("zai", "glm-4.5-air"): (0.2, 1.1),
    ("zai", "glm-4.6"): (0.6, 2.2),
    ("zai", "glm-4.7"): (0.6, 2.2),
    ("zai", "glm-5"): (1.0, 3.2),
    ("zai", "glm-5.1"): (1.4, 4.4),
    ("zai", "glm-5.2"): (1.4, 4.4),
    ("zai", "glm-5.3"): (1.4, 4.4),
    ("zai", "glm-5.3-flash"): (0.15, 0.5),
    ("zai", "glm-5.3-flashx"): (0.37, 1.25),
    ("zai", "glm-5.3-flashx-legal"): (0.37, 1.25),
    ("zai", "glm-4.5-flash"): (0.0, 0.0),
    ("zai", "glm-4.7-flash"): (0.0, 0.0),
    ("meta", "muse-ember-1.0"): (0.10, 0.50),
    ("meta", "muse-spark-1.3"): (1.25, 4.25),
    ("meta", "muse-spark-1.3-contributor"): (0.10, 0.20),
    ("meta", "muse-wonder-1.0"): (4.0, 20.0),
}
# Callable models that the provider's /models listing leaves out.
EXTRA_MODELS: dict[str, tuple[str, ...]] = {"zai": ("glm-4.7-flash", "glm-4.5-flash")}


class ProviderError(RuntimeError):
    """A provider could not be reached or listed; the message is safe to show (it never holds a key)."""


@dataclass(frozen=True)
class ModelInfo:
    provider: str
    id: str
    name: str = ""
    context: int | None = None
    price_in: float | None = None  # $ per million tokens
    price_out: float | None = None

    @property
    def spec(self) -> str:
        return f"{self.provider}:{self.id}"


@dataclass(frozen=True)
class Member:
    """One writer on the team. `price_*` is $ per million tokens; `unmetered` means the user chose not to count this model's spend."""

    provider: str
    model: str
    price_in: float | None = None
    price_out: float | None = None
    unmetered: bool = False

    @property
    def spec(self) -> str:
        return f"{self.provider}:{self.model}"

    @property
    def billing(self) -> str:
        """reported | tokens | flat | unmetered | unpriced (the last one may not run)."""
        kind = PROVIDERS[self.provider].billing
        if kind != "metered":
            return "reported" if kind == "reported" else "flat"
        if self.price_in is not None and self.price_out is not None:
            return "tokens"
        return "unmetered" if self.unmetered else "unpriced"

    def problem(self) -> str | None:
        if self.billing == "unpriced":
            return f"no known price for {self.spec}; set one, or choose not to count its spend"
        return None

    def with_price(
        self, price_in: float | None, price_out: float | None, unmetered: bool = False
    ) -> "Member":
        return Member(self.provider, self.model, price_in, price_out, unmetered)


def parse_spec(spec: str) -> tuple[str, str]:
    """`provider:model` -> (provider, model); a string without a known provider prefix is an OpenRouter model id."""
    head, sep, rest = spec.strip().partition(":")
    if sep and head in PROVIDERS and rest:
        return head, rest
    return DEFAULT_PROVIDER, spec.strip()


def canonical(spec: str) -> str:
    provider, model = parse_spec(spec)
    return f"{provider}:{model}"


def short(spec: str) -> str:
    """What the screen and report call a writer: the model's last path segment, plus @provider off OpenRouter."""
    provider, model = parse_spec(spec)
    name = model.split("/")[-1]
    return name if provider == DEFAULT_PROVIDER else f"{name}@{provider}"


def static_price(provider: str, model: str) -> tuple[float, float] | None:
    return PRICES.get((provider, model))


def member_from(info_or_spec: "ModelInfo | str") -> Member:
    """A team member with whatever price is known for it (listing price first, then the static table)."""
    if isinstance(info_or_spec, ModelInfo):
        provider, model, pin, pout = (
            info_or_spec.provider,
            info_or_spec.id,
            info_or_spec.price_in,
            info_or_spec.price_out,
        )
    else:
        provider, model = parse_spec(info_or_spec)
        pin = pout = None
    if PROVIDERS[provider].billing == "metered" and (pin is None or pout is None):
        known = static_price(provider, model)
        pin, pout = known if known else (None, None)
    return Member(provider, model, pin, pout)


def parse_price(text: str) -> tuple[float | None, float | None, bool]:
    """'0.10,0.50' (in,out $ per million) -> prices; 'free' -> 0,0; 'skip' -> do not count this model's spend. Raises ValueError."""
    t = text.strip().lower()
    if t in ("skip", "unmetered", "none"):
        return None, None, True
    if t in ("free", "0"):
        return 0.0, 0.0, False
    parts = [p for p in re.split(r"[,\s/]+", t.replace("$", "")) if p]
    if len(parts) != 2:
        raise ValueError(
            "write the input and output price per million tokens, like 0.10,0.50 (or 'free', or 'skip')"
        )
    pin, pout = float(parts[0]), float(parts[1])
    if (
        min(pin, pout) < 0
        or pin != pin
        or pout != pout
        or max(pin, pout) == float("inf")
    ):
        raise ValueError("prices must be zero or more")
    return pin, pout, False


# --------------------------------------------------------------------------- listing models
def _fetch_json(url: str, key: str | None, timeout: float = 20.0):
    headers = {"User-Agent": "deslopify-me", "Accept": "application/json"}
    if key:
        headers["Authorization"] = f"Bearer {key}"
    try:
        with urllib.request.urlopen(
            urllib.request.Request(url, headers=headers), timeout=timeout
        ) as resp:
            return json.loads(resp.read().decode("utf-8", "replace"))
    except urllib.error.HTTPError as e:
        raise ProviderError(
            f"HTTP {e.code} from {urllib.parse.urlsplit(url).netloc}"
        ) from None
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        raise ProviderError(
            f"cannot reach {urllib.parse.urlsplit(url).netloc}: {getattr(e, 'reason', e)}"
        ) from None
    except json.JSONDecodeError:
        raise ProviderError(
            f"{urllib.parse.urlsplit(url).netloc} did not return JSON"
        ) from None


def _per_million(value) -> float | None:
    try:
        x = float(value) * 1e6
    except (TypeError, ValueError):
        return None
    return round(x, 6) if x >= 0 and x == x and x != float("inf") else None


def _items(payload) -> list[dict]:
    items = payload.get("data") if isinstance(payload, dict) else payload
    return [i for i in items or [] if isinstance(i, dict) and i.get("id")]


def _parse_openrouter(payload) -> list[ModelInfo]:
    out = []
    for m in _items(payload):
        mid = str(m["id"])
        outputs = (m.get("architecture") or {}).get("output_modalities") or ["text"]
        if "text" not in outputs or mid.endswith(":batch"):
            continue
        pr = m.get("pricing") or {}
        out.append(
            ModelInfo(
                "openrouter",
                mid,
                str(m.get("name") or ""),
                m.get("context_length"),
                _per_million(pr.get("prompt")),
                _per_million(pr.get("completion")),
            )
        )
    return out


def _parse_groq(payload) -> list[ModelInfo]:
    out = []
    for m in _items(payload):
        mid = str(m["id"])
        if (m.get("output_modalities") or ["text"]) != ["text"] or re.search(
            r"guard|whisper|orpheus", mid
        ):
            continue  # classifiers, speech models: not writers
        pr = m.get("pricing") or {}
        out.append(
            ModelInfo(
                "groq",
                mid,
                str(m.get("name") or ""),
                m.get("context_window") or m.get("context_length"),
                _per_million(pr.get("prompt")),
                _per_million(pr.get("completion")),
            )
        )
    return out


def _parse_plain(provider: str):
    def parse(payload) -> list[ModelInfo]:
        return [ModelInfo(provider, str(m["id"])) for m in _items(payload)]

    return parse


def _parse_meta(payload) -> list[ModelInfo]:
    return [
        ModelInfo("meta", str(m["id"]))
        for m in _items(payload)
        if re.match(r"muse-(?!image|voice)", str(m["id"]))
    ]


_PARSERS = {
    "openrouter": _parse_openrouter,
    "groq": _parse_groq,
    "zai": _parse_plain("zai"),
    "zai-coding": _parse_plain("zai-coding"),
    "ollama": _parse_plain("ollama"),
    "meta": _parse_meta,
    "opencode-go": _parse_plain("opencode-go"),
}
_CACHE: dict[str, tuple[float, list[ModelInfo]]] = {}


def list_models(provider_id: str, refresh: bool = False) -> list[ModelInfo]:
    """The text models a provider lists, with a price where one is known. Blocking (network); call it from a worker thread."""
    provider = PROVIDERS[provider_id]
    cached = _CACHE.get(provider_id)
    if cached and not refresh and time.time() - cached[0] < LIST_TTL:
        return cached[1]
    key = provider.key()
    if key is None:
        raise ProviderError(
            f"{provider.env_hint} is not set (it is exported by ~/.zshenv, so start the app under zsh)"
        )
    models = _PARSERS[provider_id](_fetch_json(provider.models_url, key))
    have = {m.id for m in models}
    models += [
        ModelInfo(provider_id, mid)
        for mid in EXTRA_MODELS.get(provider_id, ())
        if mid not in have
    ]
    priced = []
    for m in models:
        if provider.billing == "metered" and (
            m.price_in is None or m.price_out is None
        ):
            known = static_price(provider_id.removesuffix("-coding"), m.id)
            if known:
                m = ModelInfo(m.provider, m.id, m.name, m.context, known[0], known[1])
        priced.append(m)
    priced.sort(key=lambda m: m.id.lower())
    _CACHE[provider_id] = (time.time(), priced)
    return priced


def resolve_members(
    specs: list[str],
    overrides: dict[str, tuple[float | None, float | None, bool]] | None = None,
) -> list[Member]:
    """Specs -> members with prices filled in. Providers whose listing carries prices (Groq) are listed once; a listing failure only leaves
    those models unpriced, which the caller reports. `overrides` maps a spec to a user-set (in, out, unmetered)."""
    overrides = overrides or {}
    resolved: list[Member] = []
    for spec in specs:
        member = member_from(spec)
        if member.billing == "unpriced" and member.provider in ("groq",):
            try:
                found = next(
                    (m for m in list_models(member.provider) if m.id == member.model),
                    None,
                )
            except ProviderError:
                found = None
            if found:
                member = member_from(found)
        if member.spec in overrides:
            member = member.with_price(*overrides[member.spec])
        resolved.append(member)  # the same model listed again is another writer
    return resolved


def provider_status() -> list[tuple[Provider, bool]]:
    return [(p, p.key() is not None) for p in PROVIDERS.values()]
