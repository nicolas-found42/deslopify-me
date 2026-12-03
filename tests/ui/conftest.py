import pytest

import providers
from providers import ModelInfo


@pytest.fixture
def keys(monkeypatch, tmp_path):
    for name in (
        "GROQ_API_KEY",
        "ZAI_API_KEY",
        "OLLAMA_CLOUD_API_KEY",
        "OLLAMA_API_KEY",
        "META_MUSE_API_KEY",
        "MODEL_API_KEY",
    ):
        monkeypatch.delenv(name, raising=False)
    monkeypatch.setenv("OPENROUTER_API_KEY", "placeholder")
    monkeypatch.setenv("GROQ_API_KEY", "placeholder")
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "config"))
    monkeypatch.setattr(
        providers, "list_models", lambda pid, refresh=False: LISTINGS[pid]
    )


LISTINGS = {
    "openrouter": [
        ModelInfo(
            "openrouter", "deepseek/deepseek-v4-flash", price_in=0.1, price_out=0.2
        ),
        ModelInfo("openrouter", "typesafe/jev-1.14"),
    ],
    "groq": [
        ModelInfo(
            "groq", "openai/gpt-oss-20b", context=131072, price_in=0.075, price_out=0.3
        ),
        ModelInfo("groq", "allam-2-7b"),
    ],
    "zai": [],
    "zai-coding": [],
    "ollama": [ModelInfo("ollama", "glm-5.3-flash")],
    "meta": [],
}
