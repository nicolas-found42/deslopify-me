import asyncio

import pytest
from rich.text import Text
from textual.widgets import Button, Input

from providers import Member, ModelInfo
from runner import Settings
from ui import app

pytestmark = pytest.mark.usefixtures("keys")


def test_selected_writer_shows_full_model_cost_and_key_help_on_a_small_terminal(
    monkeypatch,
):
    monkeypatch.delenv("GROQ_API_KEY")
    model = Member(
        "groq",
        "writer-author/a-model-with-a-very-long-provider-specific-name",
        0.07,
        0.12,
    )
    ui = app.DeslopApp(Settings(team=[model]), "Text to edit.")

    async def scenario():
        async with ui.run_test(size=(48, 20)) as pilot:
            screen = ui.screen
            screen.action_open_setup_panel("writer-panel")
            await pilot.pause()
            note = str(screen.query_one("#team-note").render())
            assert model.spec in note
            assert "$0.07 input, $0.12 output per million tokens" in note
            assert "Set GROQ_API_KEY and restart the app." in note
            providers = str(screen.query_one("#provider-status").render())
            assert "The judge needs an OpenRouter API key." in providers
            assert "OLLAMA_CLOUD_API_KEY" in providers and "OLLAMA_API_KEY" in providers
            assert "API key missing" in providers and "placeholder" not in providers

    asyncio.run(scenario())


def test_price_dialog_can_retry_and_a_shared_model_has_one_price():
    model = "writer-owner/model-x"
    writer = Member("groq", model, 0.07, 0.12)
    older_escalation = writer.with_price(0.21, 0.32)
    ui = app.DeslopApp(
        Settings(team=[writer, writer], escalate=older_escalation), "Text to edit."
    )

    async def scenario():
        async with ui.run_test(size=(48, 20)) as pilot:
            screen = ui.screen
            # The saved escalation price already applied to the shared generator.
            assert screen.team == [older_escalation, older_escalation]
            screen.action_open_setup_panel("writer-panel")
            await pilot.pause()
            screen.query_one("#team").focus()
            await pilot.press("p")
            pricing = ui.screen
            assert isinstance(pricing, app.PriceDialog)
            answer = pricing.query_one("#answer", Input)
            assert answer.value == "0.21,0.32"
            answer.value = "unknown"
            await pilot.press("enter")
            assert ui.screen is pricing and answer.value == "unknown"
            assert "Enter two prices" in str(pricing.query_one("#prompt-hint").render())
            answer.value = "0.3,0.5"
            await pilot.press("enter")
            await pilot.pause()
            assert [m.price_in for m in screen.team] == [0.3, 0.3]
            assert screen.escalate.price_out == 0.5
            # Choosing the model again uses its saved price and avoids a new prompt.
            screen.escalation_picked([ModelInfo("groq", model)])
            assert ui.screen is screen and screen.escalate.price_in == 0.3
            price = screen.query_one("#escalate-price", Button)
            price.focus()
            await pilot.press("enter")
            await pilot.pause()
            assert isinstance(ui.screen, app.PriceDialog)
            await pilot.press("escape")
            assert screen.escalate.price_out == 0.5

    asyncio.run(scenario())


def test_team_test_calls_each_eligible_model_once_and_hides_api_keys(monkeypatch):
    secret = "synthetic-provider-credential"
    monkeypatch.setenv("GROQ_API_KEY", secret)
    ok = Member("groq", "main", 0, 0)
    bad = Member("groq", "fallback", 0.2, 0.4)
    unpriced = Member("groq", "unpriced")
    calls = []

    class NoCredit(RuntimeError):
        status_code = 402

    class Writer:
        def __init__(self, member):
            self.member = member

        async def rewrite(self, text, temperature):
            calls.append(self.member)
            if self.member == bad:
                raise NoCredit(
                    f"Provider account has no funds for {secret}. Add credit to use this model."
                )
            return "Edited text", "", 0

    monkeypatch.setattr(
        app.engine, "make_generator", lambda member, key: Writer(member)
    )
    ui = app.DeslopApp(Settings(team=[ok, ok, unpriced], escalate=bad), "Text to edit.")

    async def scenario():
        async with ui.run_test(size=(48, 20)) as pilot:
            screen = ui.screen
            await pilot.press("ctrl+t")
            await pilot.pause()
            assert calls == [ok, bad]
            assert "Test passed" in str(screen.query_one("#team-note").render())
            escalation = str(screen.query_one("#escalate-name").render())
            assert (
                "Test failed" in escalation
                and "Check the provider account for credit" in escalation
            )
            assert (
                "Add credit to use this model." in escalation
                and secret not in escalation
            )
            assert "[key hidden]" in escalation
            assert "Set price" in screen.status[unpriced.spec].plain
            screen.action_remove()
            screen.action_remove()
            screen.set_check(ok, Text("Late test result"))
            assert ok.spec not in screen.status

    asyncio.run(scenario())
