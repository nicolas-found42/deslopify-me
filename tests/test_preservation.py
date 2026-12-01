import json
from pathlib import Path
import random
import subprocess
import sys

import pytest

import engine
import preservation
import spec
import units


def check(original, candidate):
    return spec.check(candidate, spec.Source.of(original, 'academic'))


@pytest.mark.parametrize('quote', ['“unlock endless possibilities”', '"unlock endless possibilities"', '‘unlock possibilities’', "'unlock possibilities'"])
def test_quotations_are_exact_and_not_style_targets(quote):
    text = f'Oracle says {quote} (Oracle, 2026, pp. 64–65).'
    assert spec.normalize(text) == text
    assert not spec.stock_hits(text)
    assert check(text, text.replace('unlock', 'open'))


def test_contractions_are_not_quotations():
    assert 'don’t' in preservation.editable_view('We don’t leverage tools.')
    assert 'leverage' in preservation.editable_view("We don't leverage tools.")


@pytest.mark.parametrize('citation', ['(Smith, 2026a, p. 5)', '(2026)', '(n.d.)', '(Smith, in press)', '[1, 3–5]', '[^note]', r'\citep[p. 4]{smith2026}'])
def test_citation_mutation_and_duplication_rejected(citation):
    source = f'The method may work {citation}.'
    assert check(source, source.replace(citation, ''))
    assert check(source, source + ' ' + citation)


def test_repeated_quotations_cannot_be_dropped():
    source = 'A said “hello.” B said “hello.”'
    assert check(source, 'A said “hello.” B spoke.')


def test_references_frozen_without_swallowing_next_section():
    text = '# Paper\n\n## 6. Sources\n\nSmith. (2026). *Robust results*. https://example.org\n\n## 7. Team\n\nWe leverage tools.\n'
    parts = units.split_units(text, 20)
    assert units.join_units([u.text for u in parts], parts) == text
    assert all(u.frozen for u in parts if 'Smith.' in u.text)
    assert any(not u.frozen and 'We leverage' in u.text for u in parts)
    assert not spec.stock_hits(text.replace('We leverage tools.', 'We use tools.'))
    assert check(text, text.replace('Robust results', 'Plain results'))


def test_tables_protect_contents_not_just_row_counts():
    source = 'A summary.\n\n| Company | Sales |\n| --- | --- |\n| Oracle | $10 |'
    assert check(source, source.replace('Oracle', 'Microsoft'))
    assert check(source, source.replace('$10', '$20'))


@pytest.mark.parametrize(('source', 'candidate'), [
    ('Revenue was $10. Profit was $2.', 'Revenue was $2. Profit was $10.'),
    ('A paid $10. B paid $10.', 'A paid $10. B paid.'),
    ('The change was -2.5%.', 'The change was 2.5%.'),
    ('The coefficient was 1.2e-3.', 'The coefficient was 1.2e3.'),
    ('We measured £10.', 'We measured $10.'),
])
def test_numeric_occurrences_signs_and_order(source, candidate):
    assert check(source, candidate)


def test_new_detected_name_rejected():
    assert check('Oracle earns revenue from cloud services.', 'Oracle earns revenue with Microsoft services.')


def test_code_links_and_footnotes_are_exact():
    source = 'Use [the paper](https://example.org/paper) and `x = 1`.\n\n[^a]: The finding may hold.\n    Further context.\n'
    for before, after in [('the paper', 'the book'), ('x = 1', 'x = 2'), ('Further context.', 'Other context.')]:
        assert check(source, source.replace(before, after))


def test_units_round_trip_whitespace_and_protected_multiline_quotes():
    rng = random.Random(7)
    for _ in range(50):
        text = '\n' * rng.randrange(4) + '# Title\n\nWe say “one\n\ntwo” here.\n\n' + '\n'.join(['paragraph'] * rng.randrange(5)) + '\n' * rng.randrange(4)
        parts = units.split_units(text, 3)
        assert units.join_units([u.text for u in parts], parts) == text
        assert any('“one\n\ntwo”' in u.text for u in parts)
    with pytest.raises(ValueError):
        units.join_units([], [units.Unit('x', '', False)])


@pytest.mark.parametrize('value', [None, float('nan'), float('inf'), -.1, 1.1, True, .5, .84])
def test_semantic_uncertainty_and_invalid_answers_never_accept(value):
    assert not preservation.Audit({'preserved_0': value}, ('preserved_0',)).accepted


def test_semantic_checks_cover_both_directions_and_citation_binding():
    state, questions = preservation.audit_request('The method may work (Smith, 2026).', 'The method will work (Smith, 2026).')
    assert set(questions) == {'preserved_0', 'supported_0', 'citation_0'}
    assert not preservation.Audit({}, tuple(questions)).accepted
    assert preservation.Audit(dict.fromkeys(questions, .95), tuple(questions)).accepted
    assert not preservation.Audit({}, ()).accepted


def test_citation_indices_do_not_invent_occurrence_numbers():
    source = 'A (Smith, 2026). B (Jones, 2025). C (Smith, 2026).'
    state, questions = preservation.audit_request(source, source)
    assert [v['occurrence'] for v in state['original_citations']] == [1, 1, 2]
    assert 'occurrence 1' in questions['citation_1']['instructions']
    assert 'occurrence 2' in questions['citation_2']['instructions']


def test_sentence_review_keeps_decimal_abbreviation_and_citation_context():
    source = 'Dr. Smith reported $33.989 billion (Smith et al., 2026). The trial may work.'
    assert preservation.assertions(source) == ['Dr. Smith reported $33.989 billion (Smith et al., 2026).', 'The trial may work.']
    _, questions = preservation.audit_request(source, source)
    assert {'preserved_0', 'preserved_1', 'supported_0', 'supported_1', 'citation_0'} == set(questions)


def test_outer_whitespace_and_paragraph_count_preserved():
    assert spec.restore_edges('Edited prose.', '  Original prose.\n') == '  Edited prose.\n'
    assert check('A statement.\n\nAnother statement.', 'A statement. Another statement.')


def test_academic_advisories_remain_visible_but_do_not_drive_acceptance():
    scores = dict.fromkeys(engine.BY_ID, 1.0)
    scores.update(dict.fromkeys(preservation.ACADEMIC_ADVISORY, 0.0))
    assert engine.passes(scores, engine.Config(profile='academic').bar())
    assert not engine.passes(scores, engine.Config(profile='general').bar())
    scores['faithful'] = .1
    assert not engine.passes(scores, engine.Config(profile='academic').bar(), tolerance=100)


def test_offline_cli_needs_no_key(tmp_path, monkeypatch):
    monkeypatch.delenv('OPENROUTER_API_KEY', raising=False)
    original = tmp_path / 'original.md'
    candidate = tmp_path / 'candidate.md'
    original.write_text('Revenue was $10. Profit was $2.')
    candidate.write_text('Revenue was $2. Profit was $10.')
    result = subprocess.run([sys.executable, str(Path(engine.__file__).with_name('deslop.py')), '--profile', 'academic', '--check-against', str(original), str(candidate)], capture_output=True, text=True)
    assert result.returncode == 1
    assert json.loads(result.stdout)['problems']
