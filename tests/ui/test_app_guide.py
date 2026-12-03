import asyncio

import pytest
from textual.widgets import Button, Static, TextArea

from runner import Settings
from ui.app import DeslopApp
from ui.app_guide import TOPICS, GuideScreen


@pytest.mark.parametrize("size", [(80, 24), (48, 20), (16, 3)])
def test_guide_restores_draft_and_all_topics_are_keyboard_readable(size):
    app = DeslopApp(Settings(), text="Keep this draft.")

    async def read():
        async with app.run_test(size=size) as pilot:
            setup = app.screen
            editor = setup.query_one(TextArea)
            editor.focus()
            await pilot.press("f1")
            guide = app.screen
            assert isinstance(guide, GuideScreen)
            for key, (title, paragraphs) in TOPICS.items():
                button = guide.query_one(f"#topic-{key}", Button)
                button.focus()
                await pilot.press("enter")
                detail = guide.query_one("#guide-details")
                assert detail.display and guide.focused is detail
                content = guide.query_one("#guide-copy", Static).render().plain
                assert title in content and paragraphs[-1] in content
                await pilot.press("end")
                if key == "keys":
                    assert all(
                        key_name in content
                        for key_name in (
                            "Ctrl+O",
                            "Ctrl+N",
                            "Ctrl+T",
                            "Ctrl+R",
                            "Ctrl+S",
                            "Backspace",
                        )
                    )
                if key == "connect":
                    assert "openrouter.ai/settings/keys" in content
                    assert "read -rs OPENROUTER_API_KEY" in content
                await pilot.press("escape")
                assert guide.focused is button
            await pilot.press("escape")
            assert app.screen is setup and setup.focused is editor
            assert editor.text == "Keep this draft."

    asyncio.run(read())


def test_setup_help_button_opens_guide():
    app = DeslopApp(Settings())

    async def click_help():
        async with app.run_test(size=(48, 20)) as pilot:
            assert await pilot.click("#help")
            assert isinstance(app.screen, GuideScreen)
            assert await pilot.click("#topic-writers")
            assert (
                "per million tokens"
                in app.screen.query_one("#guide-copy", Static).render().plain
            )
            await pilot.press("f1")
            assert not isinstance(app.screen, GuideScreen)

    asyncio.run(click_help())


def test_file_open_can_recover_without_losing_the_draft_or_path(tmp_path):
    from textual.widgets import Input

    binary = tmp_path / "draft.doc"
    binary.write_bytes(b"\xff")
    good = tmp_path / "après.txt"
    good.write_text("A new draft.")
    app = DeslopApp(Settings(), text="Original.")

    async def open_file():
        async with app.run_test(size=(34, 10)) as pilot:
            setup = app.screen
            await pilot.press("ctrl+o")
            answer = app.screen.query_one("#answer", Input)
            for path, phrase in [
                (binary, "UTF-8 plain text"),
                (tmp_path / "gone.txt", "Check the file path"),
            ]:
                answer.value = str(path)
                await pilot.press("enter")
                assert answer.value == str(path) and app.screen.focused is answer
                assert (
                    phrase
                    in app.screen.query_one("#prompt-hint", Static).render().plain
                )
                assert setup.query_one(TextArea).text == "Original."
            answer.value = str(good)
            await pilot.press("enter")
            assert (
                app.screen is setup and setup.query_one(TextArea).text == "A new draft."
            )

    asyncio.run(open_file())
