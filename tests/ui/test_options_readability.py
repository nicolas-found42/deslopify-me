import asyncio

import pytest
from textual.widgets import Collapsible, Input, Select, Static

import providers
import runner
from runner import Settings
from ui.app import DeslopApp


@pytest.fixture
def setup_app(monkeypatch):
    monkeypatch.setenv("OPENROUTER_API_KEY", "fixture")
    monkeypatch.setattr(providers, "list_models", lambda *_args, **_kwargs: [])
    monkeypatch.setattr(runner, "save_settings", lambda _settings: None)
    settings = Settings(
        team=[providers.Member("openrouter", "fixture/writer", 0.1, 0.2)]
    )
    app = DeslopApp(settings, "The bus leaves in the morning.")
    launches = []
    monkeypatch.setattr(
        app, "start_run", lambda settings, text: launches.append((settings, text))
    )
    return app, launches


@pytest.mark.parametrize("size", [(48, 20), (110, 30)])
def test_invalid_setting_opens_its_section_and_guides_the_next_edit(setup_app, size):
    app, launches = setup_app

    async def scenario():
        async with app.run_test(size=size) as pilot:
            screen = app.screen
            options = screen.query_one("#run-settings", Collapsible)
            target = screen.query_one("#target", Input)
            temp = screen.query_one("#temp", Input)
            await pilot.pause()
            target.value = "."
            await pilot.pause()
            assert screen.collect(reveal_error=False) is None
            assert options.collapsed and screen.focused.id != "target"

            await pilot.press("ctrl+r")
            await pilot.pause()
            assert not options.collapsed and screen.focused is target
            error = screen.query_one("#target-error", Static)
            assert "above 0 through 1" in str(error.render())
            assert 0 <= error.region.y < target.region.y < size[1]
            assert not launches

            target.value = "0.85"
            temp.value = "0.8,0.2"
            await pilot.press("ctrl+r")
            await pilot.pause()
            assert screen.focused is temp
            assert not str(error.render()).strip()
            assert "lower number first" in str(
                screen.query_one("#temp-error", Static).render()
            )
            assert not launches

            temp.value = "0.2, 0.5"
            await pilot.press("ctrl+r")
            await pilot.pause()
            assert len(launches) == 1
            settings, text = launches[0]
            assert settings.target_grade == 0.85
            assert settings.config().temp_range == (0.2, 0.5)
            assert text == "The bus leaves in the morning."

    asyncio.run(scenario())


def test_run_settings_have_visible_labels_and_preserve_entered_values(setup_app):
    app, _ = setup_app
    labels = {
        "profile": "Profile",
        "audience": "Audience",
        "allow": "Allowed terms",
        "judge": "Judge",
        "k": "Tries per round",
        "unit_words": "Words per unit",
        "polish": "Polish rounds",
        "target": "Polishing target",
        "temp": "Writer temperature range",
    }

    async def scenario():
        async with app.run_test(size=(48, 20)) as pilot:
            screen = app.screen
            options = screen.query_one("#run-settings", Collapsible)
            options.collapsed = False
            await pilot.pause()
            for name, label in labels.items():
                field = screen.query_one(f"#{name}")
                field.scroll_visible(animate=False)
                await pilot.pause()
                assert field.region.width >= 32
                assert 0 <= field.region.y < screen.size.height
                assert (
                    str(field.parent.query_one(".setting-label", Static).render())
                    == label
                )
                assert str(
                    field.parent.query_one(".setting-help", Static).render()
                ).strip()

            screen.query_one("#profile", Select).value = "academic"
            for name, value in {
                "audience": "lab supervisors",
                "allow": "robust, matrix",
                "k": "8",
                "unit_words": "175",
                "polish": "2",
                "target": "0",
                "temp": "",
            }.items():
                screen.query_one(f"#{name}", Input).value = value
            settings = screen.collect()
            assert settings is not None
            assert settings.profile == "academic"
            assert settings.audience == "lab supervisors"
            assert settings.allow == "robust, matrix"
            assert (settings.k, settings.unit_words, settings.polish) == (8, 175, 2)
            assert settings.target_grade is None
            assert settings.config().temp_range == (0.2, 0.5)

    asyncio.run(scenario())


@pytest.mark.parametrize("text", ["", "0.3", "0.4,0.2", "0,2.1", "nan,2", "0,1,2"])
def test_temperature_parser_rejects_the_same_invalid_values_as_startup(text):
    with pytest.raises(ValueError, match="lower number first"):
        runner.parse_temperature(text)
    assert any(
        "lower number first" in message for message in Settings(temp=text).problems()
    )
