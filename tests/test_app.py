import asyncio
import threading

import pytest

import engine
import preservation
import providers
import runner
from app import DeslopApp, ModelPicker, PromptDialog, RunScreen, SetupScreen
from providers import Member, ModelInfo
from runner import Run, Settings
from state import RunState

SOURCE = 'We leverage robust methods to study the sample.'
EDITED = 'We use reliable methods to study the sample.'


class Scorer:
    async def score(self, text, shuffle_seed=None):
        scores = {p.id: .99 for p in engine.BATTERY if p.kind in engine.JEV_KINDS}
        scores['stock'] = .2 if 'leverage' in text else .99
        return scores, 0

    async def faithful(self, original, text):
        return 1.0, 0

    async def audit(self, original, text):
        _, questions = preservation.audit_request(original, text)
        return preservation.Audit({key: .99 for key in questions}, tuple(questions)), 0


class Writer:
    pricing = engine.Pricing('tokens', 1.0, 2.0)

    def __init__(self, delay=0.0):
        self.delay = delay

    async def rewrite(self, prompt, temperature):
        await asyncio.sleep(self.delay)
        return EDITED, 'Plainer wording.', 0.001


def fake_launcher(tmp_path, calls, delay=0.0):
    def launch(text, settings, out_dir):
        calls.append((text, settings))
        st = RunState(cfg={'writers': [m.spec for m in settings.team], 'jev_model': settings.judge, 'budget': settings.budget or None}, source_text=text)
        result = {}

        def work():
            cfg = engine.Config(k=1, max_iters=1, repair=False, tolerance=0, polish=0, contrast_share=0)
            result['text'] = asyncio.run(engine.run(cfg, st, Scorer(), {m.spec: Writer(delay) for m in settings.team}, text))

        thread = threading.Thread(target=work, daemon=True)
        thread.start()
        return Run(st, thread, result, tmp_path, text)

    return launch


@pytest.fixture(autouse=True)
def keys(monkeypatch, tmp_path):
    for name in ('GROQ_API_KEY', 'ZAI_API_KEY', 'OLLAMA_CLOUD_API_KEY', 'OLLAMA_API_KEY', 'META_MUSE_API_KEY', 'MODEL_API_KEY'):
        monkeypatch.delenv(name, raising=False)
    monkeypatch.setenv('OPENROUTER_API_KEY', 'placeholder')
    monkeypatch.setenv('GROQ_API_KEY', 'placeholder')
    monkeypatch.setenv('XDG_CONFIG_HOME', str(tmp_path / 'config'))
    monkeypatch.setattr(providers, 'list_models', lambda pid, refresh=False: LISTINGS[pid])


LISTINGS = {
    'openrouter': [ModelInfo('openrouter', 'deepseek/deepseek-v4-flash', price_in=0.1, price_out=0.2), ModelInfo('openrouter', 'typesafe/jev-1.14')],
    'groq': [ModelInfo('groq', 'openai/gpt-oss-20b', context=131072, price_in=0.075, price_out=0.3), ModelInfo('groq', 'allam-2-7b')],
    'zai': [], 'zai-coding': [], 'ollama': [ModelInfo('ollama', 'glm-5.3-flash')], 'meta': [],
}


def drive(scenario, tmp_path, settings=None, text='', delay=0.0, **kw):
    calls = []
    app = DeslopApp(settings or Settings(team=[Member('openrouter', 'deepseek/deepseek-v4-flash')]), text, launcher=fake_launcher(tmp_path, calls, delay), **kw)

    async def go():
        async with app.run_test(size=(150, 48)) as pilot:
            await pilot.pause()
            await scenario(app, pilot, calls)

    asyncio.run(go())
    return app, calls


async def settle(pilot, seconds=0.4):
    await pilot.pause(seconds)


def test_setup_screen_lists_the_team_and_every_provider(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        assert isinstance(screen, SetupScreen)
        assert screen.query_one('#team').row_count == 1
        status = str(screen.query_one('#provider-status').render())
        assert 'OpenRouter' in status and 'Groq' in status and 'Meta Model API' in status
        assert 'META_MUSE_API_KEY' in status  # no key set: it names the variable, never a value

    drive(scenario, tmp_path)


def test_picker_adds_marked_models_from_two_providers_and_flags_unpriced_ones(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        await pilot.press('ctrl+n')
        await settle(pilot)
        picker = app.screen
        assert isinstance(picker, ModelPicker)
        picker.query_one('#provider-list').highlighted = 1  # groq
        await settle(pilot)
        table = picker.query_one('#models')
        assert table.row_count == 2
        picker.set_focus(table)
        await pilot.press('space')  # the table is sorted by name: allam-2-7b first, and no price is listed for it anywhere
        await pilot.press('down', 'space')  # openai/gpt-oss-20b: Groq lists its price
        await pilot.press('ctrl+s')
        await settle(pilot)
        assert app.screen is screen
        specs = [m.spec for m in screen.team]
        assert specs == ['openrouter:deepseek/deepseek-v4-flash', 'groq:allam-2-7b', 'groq:openai/gpt-oss-20b']
        assert screen.team[1].billing == 'unpriced'
        assert screen.team[2].billing == 'tokens'
        await pilot.press('ctrl+r')  # a model with no price blocks the run
        await settle(pilot)
        assert isinstance(app.screen, SetupScreen)
        assert 'no known price' in str(screen.query_one('#problems').render())

    drive(scenario, tmp_path)


def test_set_price_unblocks_the_run_and_a_run_shows_its_dashboard(tmp_path):
    team = Settings(team=[Member('groq', 'allam-2-7b')])

    async def scenario(app, pilot, calls):
        screen = app.screen
        screen.query_one('#team').focus()
        await pilot.press('p')
        await settle(pilot)
        assert isinstance(app.screen, PromptDialog)
        app.screen.query_one('Input').value = '0.2, 0.4'
        await pilot.press('enter')
        await settle(pilot)
        assert (screen.team[0].price_in, screen.team[0].price_out) == (0.2, 0.4)
        screen.set_text(SOURCE)
        await pilot.press('ctrl+r')
        await settle(pilot, 1.5)
        assert len(calls) == 1 and calls[0][0] == SOURCE
        assert isinstance(app.screen, RunScreen)
        assert app.last_run.state.text == EDITED
        shot = app.export_screenshot()
        assert 'DESLOPIFY' in shot
        assert 'allam-2-7b@groq' in shot  # the writer is named with its provider
        await pilot.press('u')  # use the result as the next input
        await settle(pilot)
        assert isinstance(app.screen, SetupScreen)
        assert app.screen.query_one('#text').text == EDITED

    app, calls = drive(scenario, tmp_path, team)
    assert runner.load_settings().team[0].price_in == 0.2  # the team and price are remembered, nothing else about the run


def test_empty_text_and_empty_team_are_reported_not_started(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        await pilot.press('ctrl+r')
        await settle(pilot)
        shown = str(screen.query_one('#problems').render())
        assert 'no text yet' in shown and 'team is empty' in shown
        assert not calls

    drive(scenario, tmp_path, Settings(team=[]))


def test_auto_start_opens_the_run_at_once(tmp_path):
    async def scenario(app, pilot, calls):
        await settle(pilot, 1.0)
        assert isinstance(app.screen, RunScreen)
        assert calls[0][0] == SOURCE

    drive(scenario, tmp_path, text=SOURCE, auto_start=True)


def test_invalid_number_focuses_the_field_instead_of_starting(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        screen.set_text(SOURCE)
        screen.query_one('#k').value = '0'
        await pilot.press('ctrl+r')
        await settle(pilot)
        assert not calls and isinstance(app.screen, SetupScreen)

    drive(scenario, tmp_path)


def test_the_result_is_delivered_when_the_run_ends_not_when_the_window_closes(tmp_path):
    delivered = []

    async def scenario(app, pilot, calls):
        await settle(pilot, 1.5)
        assert [r.output() for r in delivered] == [EDITED]  # still on the run screen: nothing waited for a key or a clean exit
        assert isinstance(app.screen, RunScreen)

    drive(scenario, tmp_path, text=SOURCE, auto_start=True, on_finish=delivered.append)


def test_deslop_opens_the_app_in_ghostty_unless_already_there_or_told_not_to(tmp_path, monkeypatch):
    import deslop

    source = tmp_path / 'draft.md'
    source.write_text(SOURCE)
    opened = []
    monkeypatch.setattr(deslop, 'relaunch_in_ghostty', lambda argv: opened.append(argv) or True)
    monkeypatch.delenv('TERM_PROGRAM', raising=False)
    monkeypatch.delenv('DESLOP_NO_GHOSTTY', raising=False)
    assert deslop.main([str(source), '--tui', '--budget', '0.5']) == 0
    assert opened == [[str(source), '--tui', '--budget', '0.5']]
    opened.clear()
    for env, argv in (({'TERM_PROGRAM': 'ghostty'}, ['--tui']), ({}, ['--tui', '--here']), ({'DESLOP_NO_GHOSTTY': '1'}, ['--tui'])):
        for k, v in env.items():
            monkeypatch.setenv(k, v)
        assert deslop.main([str(source), *argv]) == 2  # no terminal under pytest: it tried to open the app here, not in Ghostty
        for k in env:
            monkeypatch.delenv(k)
    assert not opened


def test_an_app_run_has_no_limits_and_ends_only_when_you_stop_it(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        assert not screen.query('#budget') and not screen.query('#max_iters') and not screen.query('#minutes') and not screen.query('#patience')
        screen.query_one('#target').value = '3'
        assert screen.collect() is None  # out of range: refused, field focused
        screen.query_one('#target').value = ''
        screen.set_text(SOURCE)
        await pilot.press('ctrl+r')
        await settle(pilot, 1.5)
        settings = calls[0][1]
        cfg = settings.config()
        assert settings.endless and cfg.endless
        assert (cfg.budget, cfg.max_iters, cfg.time_limit) == (None, None, None)

    drive(scenario, tmp_path, Settings(team=[Member('openrouter', 'deepseek/deepseek-v4-flash')], budget=0.5, max_iters=3, time_limit=60))

def test_second_stop_press_stops_now(tmp_path):
    async def scenario(app, pilot, calls):
        await settle(pilot, 0.5)
        run_screen = app.screen
        assert isinstance(run_screen, RunScreen)
        run = app.last_run
        assert run.alive  # the writer takes 30 s
        await pilot.press('s')
        assert run.state.stop_requested and not run.state.abort_requested
        await pilot.press('s')
        assert run.state.abort_requested
        await settle(pilot, 2.5)
        assert not run.alive  # in-flight tries were dropped, so it ended long before 30 s
        assert 'dropped' in run.state.outcome

    drive(scenario, tmp_path, text=SOURCE, auto_start=True, delay=30)


# --------------------------------------------------------------------------- the same model more than once
def test_a_model_with_copies_writes_that_many_shares_of_the_tries(tmp_path):
    class Counting(Writer):
        def __init__(self):
            super().__init__()
            self.calls = 0

        async def rewrite(self, prompt, temperature):
            self.calls += 1
            return await super().rewrite(prompt, temperature)

    a, b = Counting(), Counting()
    cfg = engine.Config(k=6, max_iters=1, repair=False, tolerance=0, polish=0, contrast_share=0, copies={'x:a': 2})
    st = RunState(cfg={'writers': ['x:a', 'x:b']}, source_text=SOURCE)
    asyncio.run(engine.run(cfg, st, Scorer(), {'x:a': a, 'x:b': b}, SOURCE))
    assert (a.calls, b.calls) == (4, 2)  # six tries, three shares: two for a, one for b


def test_settings_remember_a_model_added_twice():
    s = Settings(team=[Member('groq', 'allam-2-7b'), Member('ollama', 'glm-5.3-flash'), Member('groq', 'allam-2-7b')])
    back = Settings.from_dict(s.to_dict())
    assert [m.spec for m in back.team] == ['groq:allam-2-7b', 'ollama:glm-5.3-flash', 'groq:allam-2-7b']
    assert s.config().copies == {'groq:allam-2-7b': 2, 'ollama:glm-5.3-flash': 1}
    assert s.config().writers == ['groq:allam-2-7b', 'ollama:glm-5.3-flash']  # the engine still sees each model once


def test_a_model_listed_twice_is_two_writers():
    members = providers.resolve_members(['ollama:glm-5.3-flash', 'ollama:glm-5.3-flash', 'ollama:other'])
    assert [m.spec for m in members] == ['ollama:glm-5.3-flash', 'ollama:glm-5.3-flash', 'ollama:other']


def test_any_model_can_be_added_again_as_another_writer(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        assert str(screen.query_one('#add').label) == 'Add writer'
        for _ in range(2):  # the picker lists deepseek first, and it is already on the team
            await pilot.press('ctrl+n')
            await settle(pilot)
            picker = app.screen
            assert isinstance(picker, ModelPicker)
            picker.set_focus(picker.query_one('#models'))
            await pilot.press('enter')
            await settle(pilot)
        assert [m.spec for m in screen.team] == ['openrouter:deepseek/deepseek-v4-flash'] * 3
        assert screen.query_one('#team').row_count == 3
        screen.query_one('#team').focus()
        await pilot.press('d')  # removes the selected row only
        assert len(screen.team) == 2
        assert screen.query_one('#team').row_count == 2
        assert '2 writers' in str(screen.query_one('#team-note').render())

    drive(scenario, tmp_path)


def test_setup_screen_scrolls_to_start_in_a_short_window(tmp_path):
    """A zoomed-in terminal leaves few rows; the Start button and options must stay reachable."""
    calls = []
    app = DeslopApp(Settings(team=[Member('openrouter', 'deepseek/deepseek-v4-flash')]), '', launcher=fake_launcher(tmp_path, calls))

    async def go():
        async with app.run_test(size=(150, 30)) as pilot:
            await pilot.pause()
            screen = app.screen
            screen.query_one('Collapsible').collapsed = False
            await settle(pilot)
            start = screen.query_one('#start')
            start.scroll_visible(animate=False)
            await settle(pilot)
            assert start.region.y >= 1 and start.region.bottom <= screen.size.height - 1
            assert screen.get_widget_at(*start.region.center)[0] is start

    asyncio.run(go())


async def pick_escalation(app, pilot, provider_row, model_row):
    await pilot.click('#escalate-pick')
    await settle(pilot)
    picker = app.screen
    assert isinstance(picker, ModelPicker) and picker.single
    picker.query_one('#provider-list').highlighted = provider_row
    await settle(pilot)
    table = picker.query_one('#models')
    picker.set_focus(table)
    table.move_cursor(row=model_row)
    await pilot.press('space')  # marking does nothing in a single choice
    assert not picker.marked
    await pilot.press('enter')
    await settle(pilot)


def test_the_escalation_writer_is_chosen_with_the_picker_and_reaches_the_run(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        assert 'off' in str(screen.query_one('#escalate-name').render())
        await pick_escalation(app, pilot, 1, 1)  # groq, openai/gpt-oss-20b: Groq lists its price
        assert app.screen is screen and screen.escalate.spec == 'groq:openai/gpt-oss-20b'
        assert 'groq:openai/gpt-oss-20b' in str(screen.query_one('#escalate-name').render())
        screen.set_text(SOURCE)
        await pilot.press('ctrl+r')
        await settle(pilot, 1.0)
        assert len(calls) == 1

    _, calls = drive(scenario, tmp_path)
    assert calls[0][1].escalate.spec == 'groq:openai/gpt-oss-20b'
    assert calls[0][1].config().escalate == 'groq:openai/gpt-oss-20b'
    assert runner.load_settings().escalate.spec == 'groq:openai/gpt-oss-20b'


def test_an_unpriced_escalation_writer_is_asked_for_its_price_and_can_be_cleared(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        await pick_escalation(app, pilot, 1, 0)  # groq, allam-2-7b: no price listed anywhere
        assert isinstance(app.screen, PromptDialog)
        app.screen.query_one('Input').value = '0.2, 0.4'
        await pilot.press('enter')
        await settle(pilot)
        assert (screen.escalate.spec, screen.escalate.price_in, screen.escalate.price_out) == ('groq:allam-2-7b', 0.2, 0.4)
        assert '0.2,0.4' in str(screen.query_one('#escalate-name').render())
        await pilot.click('#escalate-clear')
        await settle(pilot)
        assert screen.escalate is None and screen.collect().escalate is None

    drive(scenario, tmp_path)


def test_an_unpriced_escalation_writer_is_reported_before_the_run(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        await pick_escalation(app, pilot, 1, 0)
        await pilot.press('escape')  # leave the price unset
        await settle(pilot)
        screen.set_text(SOURCE)
        await pilot.press('ctrl+r')
        await settle(pilot)
        assert not calls and 'Escalation writer' in str(screen.query_one('#problems').render())

    drive(scenario, tmp_path)
