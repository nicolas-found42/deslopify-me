import pytest

import engine
import providers
from providers import Member


class Boom(Exception):
    def __init__(self, message, status_code=None):
        super().__init__(message)
        self.status_code = status_code


class RateLimitError(Boom):
    pass


def test_bare_ids_are_openrouter_and_prefixed_ids_name_their_provider():
    assert providers.parse_spec("deepseek/deepseek-v4-flash") == (
        "openrouter",
        "deepseek/deepseek-v4-flash",
    )
    assert providers.parse_spec("groq:openai/gpt-oss-20b") == (
        "groq",
        "openai/gpt-oss-20b",
    )
    assert providers.parse_spec("openrouter:meta-llama/x:free") == (
        "openrouter",
        "meta-llama/x:free",
    )
    assert providers.parse_spec("google/gemini:free") == (
        "openrouter",
        "google/gemini:free",
    )  # a colon alone is not a provider prefix
    assert providers.parse_spec("ollama:gpt-oss:20b") == ("ollama", "gpt-oss:20b")
    assert providers.canonical("x/y") == "openrouter:x/y"
    assert providers.short("groq:openai/gpt-oss-20b") == "gpt-oss-20b@groq"
    assert providers.short("deepseek/deepseek-v4-flash") == "deepseek-v4-flash"


def test_every_provider_has_a_key_variable_and_the_zshenv_names_resolve(monkeypatch):
    for p in providers.PROVIDERS.values():
        for name in p.env:
            monkeypatch.delenv(name, raising=False)
    monkeypatch.setenv("META_MUSE_API_KEY", "m")
    monkeypatch.setenv("OLLAMA_CLOUD_API_KEY", "o")
    assert providers.PROVIDERS["meta"].key() == "m"
    assert providers.PROVIDERS["ollama"].key() == "o"
    assert providers.PROVIDERS["groq"].key() is None
    monkeypatch.setenv("ZAI_API_KEY", "z")  # one key serves both Z.ai endpoints
    assert (
        providers.PROVIDERS["zai"].key()
        == providers.PROVIDERS["zai-coding"].key()
        == "z"
    )


def test_billing_kinds_and_the_unpriced_block():
    assert Member("openrouter", "a/b").billing == "reported"
    assert Member("ollama", "glm-5.3-flash").billing == "flat"
    assert Member("zai-coding", "glm-5.3-flash").billing == "flat"
    assert Member("groq", "allam-2-7b").billing == "unpriced"
    assert Member("groq", "allam-2-7b").problem()
    assert Member("groq", "allam-2-7b", 0.1, 0.2).billing == "tokens"
    assert Member("groq", "allam-2-7b", unmetered=True).billing == "unmetered"
    assert (
        providers.member_from("zai:glm-5.3-flash").billing == "tokens"
    )  # the static price table
    assert (
        providers.member_from("meta:muse-spark-1.1").billing == "unpriced"
    )  # not in the table: never guessed


@pytest.mark.parametrize(
    "text,expected",
    [
        ("0.10,0.50", (0.1, 0.5, False)),
        ("$1 / 4", (1.0, 4.0, False)),
        ("free", (0.0, 0.0, False)),
        ("skip", (None, None, True)),
    ],
)
def test_parse_price(text, expected):
    assert providers.parse_price(text) == expected


@pytest.mark.parametrize("text", ["0.1", "a,b", "-1,2", "nan,1", ""])
def test_parse_price_rejects_bad_input(text):
    with pytest.raises(ValueError):
        providers.parse_price(text)


def test_listings_are_filtered_and_priced(monkeypatch):
    payloads = {
        "groq": {
            "data": [
                {
                    "id": "openai/gpt-oss-20b",
                    "output_modalities": ["text"],
                    "context_window": 131072,
                    "pricing": {"prompt": "0.000000075", "completion": "0.0000003"},
                },
                {"id": "whisper-large-v3", "output_modalities": ["transcription"]},
                {
                    "id": "meta-llama/llama-prompt-guard-2-22m",
                    "output_modalities": ["text"],
                },
                {"id": "allam-2-7b", "output_modalities": ["text"], "pricing": None},
            ]
        },
        "meta": {
            "data": [
                {"id": "muse-ember-1.0"},
                {"id": "muse-image-1.0"},
                {"id": "sam-3.1"},
                {"id": "muse-spark-1.2"},
            ]
        },
        "zai": {"data": [{"id": "glm-5.3-flash"}, {"id": "glm-4.5"}]},
    }
    for p in payloads:
        monkeypatch.setenv(providers.PROVIDERS[p].env[0], "placeholder")
    monkeypatch.setattr(
        providers,
        "_fetch_json",
        lambda url, key, timeout=20.0: payloads[
            next(p for p in payloads if providers.PROVIDERS[p].models_url == url)
        ],
    )
    providers._CACHE.clear()
    groq = {m.id: m for m in providers.list_models("groq")}
    assert set(groq) == {"openai/gpt-oss-20b", "allam-2-7b"}
    assert (
        groq["openai/gpt-oss-20b"].price_in,
        groq["openai/gpt-oss-20b"].price_out,
    ) == (0.075, 0.3)
    assert groq["allam-2-7b"].price_in is None
    meta = {m.id: m for m in providers.list_models("meta")}
    assert set(meta) == {"muse-ember-1.0", "muse-spark-1.2"}
    assert (meta["muse-ember-1.0"].price_in, meta["muse-ember-1.0"].price_out) == (
        0.1,
        0.5,
    )
    assert meta["muse-spark-1.2"].price_in is None
    zai = {m.id: m for m in providers.list_models("zai")}
    assert (
        "glm-4.5-flash" in zai and zai["glm-4.5-flash"].price_out == 0.0
    )  # callable but unlisted: added, free


def test_a_missing_key_is_a_clear_error_that_names_only_the_variable(monkeypatch):
    monkeypatch.delenv("GROQ_API_KEY", raising=False)
    providers._CACHE.clear()
    with pytest.raises(providers.ProviderError, match="GROQ_API_KEY is not set"):
        providers.list_models("groq")


def test_token_pricing_counts_usage_and_refuses_to_guess():
    pricing = engine.Pricing("tokens", 0.10, 0.50)
    usage = type("U", (), {"prompt_tokens": 1000, "completion_tokens": 2000})()
    assert pricing.cost(usage) == pytest.approx((1000 * 0.10 + 2000 * 0.50) / 1e6)
    with pytest.raises(engine.CostUnavailable):
        pricing.cost(None)
    with pytest.raises(engine.CostUnavailable):
        pricing.cost(type("U", (), {"prompt_tokens": True, "completion_tokens": 5})())
    assert engine.Pricing("flat").cost(None) == 0.0
    assert engine.Pricing("unmetered").cost(None) == 0.0


def test_unpriced_member_cannot_get_a_generator():
    with pytest.raises(ValueError, match="no known price"):
        engine.make_generator(Member("groq", "allam-2-7b"), "placeholder")


def test_account_errors_are_fatal_but_throttling_is_not():
    # Z.ai answers an empty balance and a plan without the model with HTTP 429.
    assert (
        engine.classify_error(
            RateLimitError(
                "Error code: 429 - {'error': {'code': '1113', 'message': 'Insufficient balance or no resource package. Please recharge.'}}",
                429,
            )
        )
        == "fatal"
    )
    assert (
        engine.classify_error(
            RateLimitError(
                "Your current subscription plan does not yet include access to GLM-5.3-FlashX",
                429,
            )
        )
        == "fatal"
    )
    assert (
        engine.classify_error(Boom("Billing verification failed. Billing Issue.", 402))
        == "fatal"
    )
    assert engine.classify_error(Boom("nope", 401)) == "fatal"
    # Groq's rate-limit text links to its billing page; it is a pause, not a dead account.
    assert (
        engine.classify_error(
            RateLimitError(
                "Rate limit reached ... Need more tokens? Upgrade at https://console.groq.com/settings/billing",
                429,
            )
        )
        == "transient"
    )
    assert engine.classify_error(RateLimitError("overloaded", 429)) == "transient"
    assert engine.classify_error(ValueError("empty or unparsable reply")) == "other"


def test_a_fatal_writer_is_skipped_at_once_and_the_run_continues_on_the_others():
    import asyncio

    from state import RunState

    class Scorer:
        async def score(self, text, shuffle_seed=None):
            scores = {p.id: 0.99 for p in engine.BATTERY if p.kind in engine.JEV_KINDS}
            scores["stock"] = 0.2 if "leverage" in text else 0.99
            return scores, 0

        async def faithful(self, original, text):
            return 1.0, 0

        async def audit(self, original, text):
            from policy import preservation

            _, questions = preservation.audit_request(original, text)
            return preservation.Audit(
                {key: 0.99 for key in questions}, tuple(questions)
            ), 0

    class Dead:
        calls = 0

        async def rewrite(self, prompt, temperature):
            Dead.calls += 1
            raise Boom("Billing verification failed. Billing Issue.", 402)

    class Good:
        async def rewrite(self, prompt, temperature):
            return "We use reliable methods to study the sample.", "Plainer.", 0

    source = "We leverage robust methods to study the sample."
    st = RunState(cfg={}, source_text=source)
    cfg = engine.Config(
        k=6, max_iters=1, repair=False, tolerance=0, polish=0, contrast_share=0
    )
    result = asyncio.run(
        engine.run(cfg, st, Scorer(), {"meta:muse": Dead(), "good": Good()}, source)
    )
    assert result == "We use reliable methods to study the sample."
    assert st.model_stats["meta:muse"]["tripped"]
    assert any("cannot be used" in msg for _, msg, _ in st.logq)


def test_adaptive_generator_drops_a_rejected_field_once_and_keeps_openrouter_intact(
    monkeypatch,
):
    import asyncio
    from types import SimpleNamespace

    class Rejected(Boom):
        pass

    sent = []

    class Completions:
        async def create(self, **kw):
            sent.append(
                sorted(
                    k
                    for k in kw
                    if k in ("extra_body", "response_format", "stream_options")
                )
            )
            if "extra_body" in kw:
                raise Rejected(
                    "Error code: 400 - unknown parameter: 'thinking' in extra_body", 400
                )

            async def stream():
                yield SimpleNamespace(
                    usage=None,
                    choices=[
                        SimpleNamespace(
                            delta=SimpleNamespace(
                                content='{"text": "ok", "change": "x"}'
                            )
                        )
                    ],
                )
                yield SimpleNamespace(
                    usage=SimpleNamespace(prompt_tokens=10, completion_tokens=5),
                    choices=[],
                )

            return stream()

    # This test exercises adaptive request handling, not a network client's environment/proxy setup.
    import openai

    monkeypatch.setattr(openai, "AsyncOpenAI", lambda **kw: SimpleNamespace())
    member = Member("zai", "glm-5.3-flash", 0.15, 0.5)
    gen = engine.make_generator(member, "placeholder")
    gen.client = SimpleNamespace(chat=SimpleNamespace(completions=Completions()))
    text, change, cost = asyncio.run(gen.rewrite("hi", 0.2))
    assert text == "ok" and cost == pytest.approx((10 * 0.15 + 5 * 0.5) / 1e6)
    assert sent[0] == ["extra_body", "response_format", "stream_options"] and sent[
        1
    ] == ["response_format", "stream_options"]
    asyncio.run(gen.rewrite("again", 0.2))
    assert sent[2] == [
        "response_format",
        "stream_options",
    ]  # remembered: no second rejected call

    openrouter = engine.make_generator(
        Member("openrouter", "deepseek/deepseek-v4-flash"), "placeholder"
    )
    assert (
        not openrouter.adaptive
    )  # its extra_body holds the price cap and must never be dropped
