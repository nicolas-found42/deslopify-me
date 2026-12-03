import asyncio

import pytest
from textual.widgets import Collapsible, Input, Static, TextArea

from providers import Member
from runner import Settings
from tests.support.app import SOURCE, fake_launcher
from ui import app as app_module
from ui.app import DeslopApp, SetupScreen

pytestmark = pytest.mark.usefixtures("keys")


@pytest.mark.parametrize("size", [(35, 13), (48, 20), (80, 24), (150, 48)])
@pytest.mark.parametrize(
    "team", [[], [Member("openrouter", "deepseek/deepseek-v4-flash")]]
)
def test_setup_starts_at_the_editor_with_controls_in_view(tmp_path, size, team):
    calls = []
    app = DeslopApp(Settings(team=team), launcher=fake_launcher(tmp_path, calls))

    async def scenario():
        async with app.run_test(size=size) as pilot:
            await pilot.pause()
            setup = app.screen
            assert isinstance(setup, SetupScreen)
            assert setup.focused is setup.query_one("#text", TextArea)
            for widget_id in (
                "setup-title",
                "help",
                "text",
                "count",
                "load",
                "paste",
                "clear",
                "readiness",
                "start",
            ):
                widget = setup.query_one(f"#{widget_id}")
                region = widget.region
                assert 0 <= region.x < region.right <= size[0], (widget_id, region)
                assert 0 <= region.y < region.bottom <= size[1], (widget_id, region)
                assert setup.get_widget_at(*region.center)[0] is widget
            assert setup.query_one("#writer-panel", Collapsible).collapsed
            assert setup.query_one("#run-settings", Collapsible).collapsed
            readiness = str(setup.query_one("#readiness", Static).render())
            assert (
                "Add text to start." if team else "Add text and a writer to start."
            ) in readiness
            assert calls == []

    asyncio.run(scenario())


def test_setup_paste_updates_readiness_and_starts_from_the_button(
    tmp_path, monkeypatch
):
    calls = []
    monkeypatch.setattr(app_module, "clipboard_read", lambda: SOURCE)
    app = DeslopApp(
        Settings(team=[Member("openrouter", "deepseek/deepseek-v4-flash")]),
        launcher=fake_launcher(tmp_path, calls),
    )

    async def scenario():
        async with app.run_test(size=(48, 20)) as pilot:
            await pilot.press("ctrl+r")
            setup = app.screen
            assert calls == []
            assert setup.focused is setup.query_one("#text", TextArea)
            await pilot.click("#paste")
            assert setup.query_one("#text", TextArea).text == SOURCE
            assert setup.focused is setup.query_one("#text", TextArea)
            assert "Ready to start." in str(
                setup.query_one("#readiness", Static).render()
            )
            assert not setup.query_one("#problems", Static).display
            await pilot.click("#start")
            assert len(calls) == 1 and calls[0][0] == SOURCE

    asyncio.run(scenario())


@pytest.mark.parametrize("size", [(35, 13), (48, 20), (80, 24)])
def test_setup_shows_run_consequences_before_start(tmp_path, size):
    app = DeslopApp(
        Settings(team=[Member("openrouter", "deepseek/deepseek-v4-flash")]),
        SOURCE,
        launcher=fake_launcher(tmp_path, []),
    )

    async def scenario():
        async with app.run_test(size=size) as pilot:
            await pilot.pause()
            setup = app.screen
            readiness = setup.query_one("#readiness", Static)
            start = setup.query_one("#start")
            text = str(readiness.render())
            assert "Model services receive your text and may charge." in text
            assert "No app spending cap." in text
            assert "s stops after the round. x stops now." in text
            assert 0 <= readiness.region.y < readiness.region.bottom <= start.region.y
            assert start.region.bottom <= size[1]
            assert setup.get_widget_at(*start.region.center)[0] is start

    asyncio.run(scenario())


def test_setup_readiness_link_reveals_missing_judge_key(tmp_path, monkeypatch):
    monkeypatch.delenv("OPENROUTER_API_KEY")
    calls = []
    member = Member("groq", "openai/gpt-oss-20b", 0.075, 0.3)
    app = DeslopApp(
        Settings(team=[member]), SOURCE, launcher=fake_launcher(tmp_path, calls)
    )

    async def scenario():
        async with app.run_test(size=(48, 20)) as pilot:
            setup = app.screen
            assert "OpenRouter API key" in str(
                setup.query_one("#readiness", Static).render()
            )
            await pilot.click("#readiness", offset=(1, 0))
            assert not setup.query_one("#writer-panel", Collapsible).collapsed
            assert not setup.query_one("#provider-panel", Collapsible).collapsed
            await pilot.press("ctrl+r")
            problems = setup.query_one("#problems", Static)
            assert problems.display
            assert "OPENROUTER_API_KEY" in str(problems.render())
            assert calls == []

    asyncio.run(scenario())


def test_setup_readiness_tracks_invalid_and_fixed_settings_without_moving_editor_focus(
    tmp_path,
):
    app = DeslopApp(
        Settings(team=[Member("openrouter", "deepseek/deepseek-v4-flash")]),
        SOURCE,
        launcher=fake_launcher(tmp_path, []),
    )

    async def scenario():
        async with app.run_test(size=(48, 20)) as pilot:
            setup = app.screen
            editor = setup.query_one("#text", TextArea)
            readiness = setup.query_one("#readiness", Static)
            setup.query_one("#k", Input).value = "0"
            await pilot.pause()
            assert "Check Run settings" in str(readiness.render())
            assert (
                setup.focused is editor
                and setup.query_one("#run-settings", Collapsible).collapsed
            )
            setup.query_one("#k", Input).value = "2"
            await pilot.pause()
            assert "Ready to start." in str(readiness.render())

    asyncio.run(scenario())
