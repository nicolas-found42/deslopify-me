import asyncio
import threading
from html import unescape

import pytest
from textual.containers import VerticalScroll
from textual.widgets import DataTable, Input, OptionList, TextArea

from providers import ModelInfo
from runner import Settings
from ui.app import (
    DeslopApp,
    ModelPicker,
    PromptDialog,
    ReadingDialog,
    RunMenu,
    SetupScreen,
)

LONG_ID = "lab/" + "writer-with-a-long-model-name-" * 3 + "v2"
FIRST = ModelInfo(
    "openrouter", LONG_ID, context=131072, price_in=0.0000125, price_out=0.0082
)
SECOND = ModelInfo(
    "openrouter", "lab/zeta", context=192000, price_in=0.01, price_out=0.005
)
GROQ = ModelInfo("groq", "lab/writer", context=12289, price_in=0.42, price_out=0.7)


async def wait_for(pilot, condition):
    for _ in range(20):
        if condition():
            return
        await pilot.pause(0.025)
    assert condition()


async def menu_choice(app, pilot, key):
    assert isinstance(app.screen, RunMenu)
    options = app.screen.query_one(OptionList)
    options.highlighted = options.get_option_index(key)
    await pilot.press("enter")


def screenshot_text(app):
    return " ".join(unescape(app.export_screenshot()).split())


@pytest.mark.parametrize("size", [(48, 20), (16, 3)])
def test_picker_can_read_complete_details_sort_and_add_at_high_zoom(monkeypatch, size):
    monkeypatch.setenv("OPENROUTER_API_KEY", "placeholder")
    picker = ModelPicker(
        set(), lambda provider: [FIRST, SECOND] if provider == "openrouter" else []
    )
    app = DeslopApp(Settings(team=[]), "")
    chosen = []

    async def scenario():
        async with app.run_test(size=size) as pilot:
            await app.push_screen(picker, chosen.append)
            table = picker.query_one(DataTable)
            await wait_for(pilot, lambda: table.row_count == 2)
            assert table.region.width >= size[0] - 5
            assert table.region.height >= 1
            assert "F1 Menu" in screenshot_text(app)

            if size[0] >= 20:
                await pilot.click("#picker-keys", offset=(11, 0))
            else:
                await pilot.press("f1")
                await menu_choice(app, pilot, "details")
            assert isinstance(app.screen, ReadingDialog)
            assert FIRST.spec in app.screen.details
            assert (
                "$0.0000125" in app.screen.details and "$0.0082" in app.screen.details
            )
            assert "131,072 tokens" in app.screen.details
            reader = app.screen.query_one(VerticalScroll)
            if size[0] < 20:
                await pilot.press("end")
                await wait_for(pilot, lambda: reader.scroll_y > 0)
            assert "Esc Close" in screenshot_text(app)
            await pilot.press("escape")
            assert app.screen is picker

            await pilot.press("f1")
            await menu_choice(app, pilot, "sort_models")
            await menu_choice(app, pilot, "out")
            assert picker.shown == [SECOND, FIRST]
            await pilot.press("f1")
            await menu_choice(app, pilot, "sort_models")
            await menu_choice(app, pilot, "out")
            assert picker.shown == [FIRST, SECOND]

            picker.query_one(Input).value = "ZETA"
            await wait_for(pilot, lambda: table.row_count == 1)
            await pilot.press("enter", "enter")
            assert chosen == [[SECOND]]

    asyncio.run(scenario())


def test_picker_cannot_add_a_row_from_a_provider_that_is_no_longer_selected(
    monkeypatch,
):
    monkeypatch.setenv("OPENROUTER_API_KEY", "placeholder")
    monkeypatch.setenv("GROQ_API_KEY", "placeholder")
    release = threading.Event()

    def list_models(provider):
        if provider == "groq":
            assert release.wait(3)
            return [GROQ]
        return [FIRST]

    picker = ModelPicker(set(), list_models)
    app = DeslopApp(Settings(team=[]), "")
    chosen = []

    async def scenario():
        async with app.run_test(size=(48, 20)) as pilot:
            await app.push_screen(picker, chosen.append)
            await wait_for(pilot, lambda: picker.shown == [FIRST])
            await pilot.press("f1")
            await menu_choice(app, pilot, "providers")
            await menu_choice(app, pilot, "groq")
            assert picker.current == "groq" and picker.shown == []
            await pilot.press("ctrl+s")
            assert app.screen is picker and chosen == []
            release.set()
            await wait_for(pilot, lambda: picker.shown == [GROQ])
            await pilot.press("ctrl+s")
            assert chosen == [[GROQ]]

    try:
        asyncio.run(scenario())
    finally:
        release.set()


@pytest.mark.parametrize("old_result", ["succeeds", "fails"])
def test_picker_ignores_an_old_response_after_returning_to_a_provider(
    monkeypatch, old_result
):
    monkeypatch.setenv("OPENROUTER_API_KEY", "placeholder")
    first_started = threading.Event()
    older_released = threading.Event()
    older_finished = threading.Event()
    calls = 0

    def list_models(provider):
        nonlocal calls
        if provider == "groq":
            return [GROQ]
        calls += 1
        if calls != 1:
            return [SECOND]
        first_started.set()
        try:
            assert older_released.wait(3)
            if old_result == "fails":
                raise RuntimeError("Old request failed")
            return [FIRST]
        finally:
            older_finished.set()

    picker = ModelPicker(set(), list_models)
    app = DeslopApp(Settings(team=[]), "")
    chosen = []

    async def scenario():
        async with app.run_test(size=(48, 20)) as pilot:
            await app.push_screen(picker, chosen.append)
            await wait_for(pilot, first_started.is_set)
            for provider in ("groq", "openrouter"):
                await pilot.press("f1")
                await menu_choice(app, pilot, "providers")
                await menu_choice(app, pilot, provider)
            await wait_for(pilot, lambda: picker.shown == [SECOND])
            older_released.set()
            await wait_for(pilot, older_finished.is_set)
            await pilot.pause(0.15)
            assert picker.query_one(DataTable).row_count == 1
            assert picker.shown == [SECOND]
            assert "Old request failed" not in picker.status_text
            await pilot.press("ctrl+s")
            assert chosen == [[SECOND]]

    try:
        asyncio.run(scenario())
    finally:
        older_released.set()


@pytest.mark.parametrize("size", [(34, 10), (16, 3)])
def test_open_text_dialog_keeps_field_submit_cancel_and_help_reachable(tmp_path, size):
    app = DeslopApp(Settings(team=[]), "Existing text")
    path = tmp_path / "new text.md"
    path.write_text("Replacement text")

    async def scenario():
        async with app.run_test(size=size) as pilot:
            setup = app.screen
            assert isinstance(setup, SetupScreen)
            await pilot.press("ctrl+o")
            dialog = app.screen
            assert isinstance(dialog, PromptDialog)
            assert dialog.query_one(Input).region.bottom <= size[1]
            shown = screenshot_text(app)
            assert "Enter Open" in shown and "F1 Help" in shown and "Esc" in shown
            await pilot.press("f1")
            assert isinstance(app.screen, ReadingDialog)
            assert "Markdown file" in app.screen.details
            await pilot.press("escape", "escape")
            assert setup.query_one(TextArea).text == "Existing text"
            await pilot.press("ctrl+o")
            app.screen.query_one(Input).value = str(path)
            await pilot.press("enter")
            assert setup.query_one(TextArea).text == "Replacement text"

    asyncio.run(scenario())
