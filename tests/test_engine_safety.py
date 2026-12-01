import asyncio
from types import SimpleNamespace

import pytest

import engine
import preservation
from state import RunState


class Scorer:
    def __init__(self, probability=.95, error=None):
        self.probability = probability
        self.error = error
        self.audit_calls = 0
        self.scored_texts = []

    async def score(self, text, shuffle_seed=None):
        self.scored_texts.append(text)
        return {p.id: .99 for p in engine.BATTERY if p.kind in engine.JEV_KINDS}, 0

    async def faithful(self, original, text):
        return 1.0, 0

    async def audit(self, original, text):
        self.audit_calls += 1
        if self.error:
            raise self.error
        _, questions = preservation.audit_request(original, text)
        return preservation.Audit(dict.fromkeys(questions, self.probability), tuple(questions)), 0


class Writer:
    def __init__(self, text):
        self.text = text
        self.calls = 0

    async def rewrite(self, prompt, temperature):
        self.calls += 1
        return self.text, 'Simplified wording.', 0


def run(source, rewrite, scorer=None):
    st = RunState(cfg={}, source_text=source)
    scorer = scorer or Scorer()
    cfg = engine.Config(profile='academic', k=1, max_iters=1, repair=False, tolerance=0, polish=0, contrast_share=0)
    result = asyncio.run(engine.run(cfg, st, scorer, Writer(rewrite), source))
    return result, st, scorer


def test_safe_edit_can_replace_source():
    source = 'We leverage robust methods to study the sample.\n'
    rewrite = 'We use reliable methods to study the sample.\n'
    result, st, scorer = run(source, rewrite)
    assert result == rewrite
    assert st.success
    assert scorer.audit_calls == 1


def test_high_style_and_whole_passage_fidelity_cannot_override_uncertain_claims():
    source = 'We leverage robust tools. Software produces cash.'
    candidate = 'We use tools.'
    result, st, scorer = run(source, candidate, Scorer(.5))
    assert result == source
    assert not st.success
    assert st.funnel['semantic'] == 1


def test_quote_corruption_rejected_before_semantic_calls():
    source = 'We leverage tools. Oracle says “unlock possibilities” (Oracle, 2026).'
    result, st, scorer = run(source, source.replace('unlock', 'open'))
    assert result == source
    assert scorer.audit_calls == 0
    assert all('unlock possibilities' not in t for t in scorer.scored_texts)


def test_semantic_api_error_is_not_a_positive_answer():
    source = 'We leverage robust methods to study the sample.'
    result, st, scorer = run(source, 'We use reliable methods to study the sample.', Scorer(error=RuntimeError('offline')))
    assert result == source
    assert not st.success


def test_frozen_document_round_trip_has_no_model_calls():
    source = '\n# Sources\n\nSmith. (2026). *Robust results*.\n\n'
    result, st, scorer = run(source, 'wrong')
    assert result == source
    assert st.success
    assert not scorer.scored_texts


def test_missing_academic_audit_fails_closed():
    st = RunState(cfg={})
    with pytest.raises(TypeError):
        asyncio.run(engine.run(engine.Config(profile='academic'), st, object(), Writer('x'), 'Source.'))
    assert st.text == 'Source.'
    assert not st.success


@pytest.mark.parametrize('value', [None, -1, float('nan'), True])
def test_unknown_or_invalid_cost_is_not_treated_as_free(value):
    response = SimpleNamespace(raw_http_response=SimpleNamespace(json=lambda: {'usage': {'cost': value}}))
    with pytest.raises(engine.CostUnavailable):
        engine._cost(response)


@pytest.mark.parametrize('value', [None, 'unknown', -1, float('inf'), True])
def test_writer_cost_errors_stop_accounting(value):
    with pytest.raises(engine.CostUnavailable):
        engine.writer_cost(value)


def test_writer_trimming_cannot_merge_paragraph_boundaries():
    source = 'We leverage robust methods to study the sample.\n'
    result, st, scorer = run(source, 'We use reliable methods to study the sample.')
    assert result.endswith('\n')
    assert st.success


def test_cli_failure_does_not_overwrite_existing_output(tmp_path, monkeypatch, capsys):
    import deslop

    class FailedClient:
        def __init__(self, *args, **kwargs):
            pass

        async def __aenter__(self):
            raise RuntimeError('Synthetic connection failure')

        async def __aexit__(self, *args):
            pass

    monkeypatch.setenv('OPENROUTER_API_KEY', 'offline-placeholder')
    monkeypatch.setattr(engine, 'JevScorer', FailedClient)
    source = tmp_path / 'source.md'
    destination = tmp_path / 'edited.md'
    source.write_text('An original statement.')
    destination.write_text('Keep this existing output.')
    code = deslop.main([str(source), '-o', str(destination), '--profile', 'academic', '--out-dir', str(tmp_path / 'run')])
    captured = capsys.readouterr()
    assert code == 1
    assert 'Synthetic connection failure' in captured.err
    assert destination.read_text() == 'Keep this existing output.'
    assert not captured.out


def test_billing_failure_cancels_other_inflight_candidates():
    cancelled = []

    class ExpensiveFailure:
        async def rewrite(self, prompt, temperature):
            await asyncio.sleep(.01)
            raise engine.CostUnavailable('Missing billing metadata')

    class Inflight:
        async def rewrite(self, prompt, temperature):
            try:
                await asyncio.sleep(10)
            except asyncio.CancelledError:
                cancelled.append(True)
                raise

    source = 'We leverage robust methods to study the sample.'
    st = RunState(cfg={}, source_text=source)
    cfg = engine.Config(profile='academic', k=2, max_iters=1, tolerance=0, contrast_share=0)
    with pytest.raises(engine.CostUnavailable):
        asyncio.run(engine.run(cfg, st, Scorer(), {'failure': ExpensiveFailure(), 'inflight': Inflight()}, source))
    assert cancelled
    assert st.text == source
    assert st.status == 'error'


def test_sdk_probability_coercion_does_not_approve_malformed_answer():
    class Client:
        async def system_one(self, state, questions):
            raw = {'answers': {k: {'type': 'noul', 'noul': True} for k in questions}, 'usage': {'cost': 0}}
            return SimpleNamespace(raw_http_response=SimpleNamespace(json=lambda: raw))

    scorer = object.__new__(engine.JevScorer)
    scorer.client = Client()
    scorer.request_dir = None
    scorer.request_number = 0
    audit, cost = asyncio.run(scorer.audit('The sample was measured.', 'The sample was measured.'))
    assert not audit.accepted
