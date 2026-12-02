"""Behavioral regression tests for shared prose analysis and contextual evidence."""
import pytest

import battery
import preservation
import spec
import units


def pids(text, **kwargs):
    return {row['parameter_id'] for row in spec.findings(text, **kwargs)}


def test_fractional_and_excess_never_passes_historical_diagnostic_floor():
    text = ' '.join(['and'] * 9 + ['word'] * 211) + '.'
    assert len(spec.words(text)) == 220
    assert spec._and_excess(text) == pytest.approx(.2)
    assert spec.COMPUTED['and_chain'](text) < .8
    assert 'and_chain' in pids(text)


def test_lists_and_running_prose_use_same_and_denominator():
    content = ['Apples and pears were packed for delivery today.'] * 20
    prose = ' '.join(content)
    bullets = '\n'.join('- ' + value for value in content)
    assert spec.words(prose) == spec.words(bullets)
    assert spec._and_excess(prose) == spec._and_excess(bullets)
    assert spec.COMPUTED['and_chain'](prose) == spec.COMPUTED['and_chain'](bullets)


def test_wrapped_sentence_and_lowercase_next_sentence_are_recognized():
    text = 'The team wrote the report\nand checked every number. then they sent it.'
    assert len(spec.prose_sentences(text)) == 2
    assert spec.prose_sentences(text)[0].endswith('number.')


def test_abbreviations_decimals_and_inline_citation_share_one_sentence():
    text = 'Dr. Smith measured $33.989 million (Smith et al., 2026). Results may change.'
    assert len(spec.prose_sentences(text)) == 2
    assert preservation.assertions(text) == [
        'Dr. Smith measured $33.989 million (Smith et al., 2026).', 'Results may change.']


def test_numeric_commas_and_ranges_are_not_rhetorical_punctuation():
    text = 'We paid 1,000,000 dollars, 2,000 euros, and 3,000 pounds for 10–12 units.'
    assert 'commas' not in pids(text)
    assert 'dash' not in pids(text)
    assert spec.COMPUTED['commas'](text) == 1
    assert spec.n_dashes('Revenue rose 10–12% — the range was expected.') == 1
    assert spec.normalize(text) == text


def test_normalization_never_performs_unreviewed_punctuation_edits():
    text = 'We don’t agree — the evidence is incomplete. “Don’t alter me.”'
    assert spec.normalize(text, 'general') == text
    assert spec.normalize(text, 'academic') == text
    assert "don't" in spec.analysis_view(text).casefold()
    assert len(spec.analysis_view(text)) == len(text)


def test_curly_apostrophe_candidates_keep_exact_original_offsets():
    text = 'A note. Don’t hesitate to call. It’s not just fast, but useful.'
    rows = spec.findings(text)
    assert {'chatbot', 'negpar'} <= {row['parameter_id'] for row in rows}
    assert any('Don’t' in row['text'] for row in rows)
    for row in rows:
        assert text[row['start']:row['end']] == row['text']
        assert row['start'] < row['end']


def test_allowed_terms_reach_findings_counts_and_prompt_feedback():
    text = 'We measure financial leverage using this formula.'
    assert 'stock' in pids(text)
    assert 'stock' not in pids(text, allow=('LEVERAGE',))
    assert spec.stock_hits(text, frozenset({'LEVERAGE'})) == []
    assert spec.computed_scores(text, allow=('leverage',))['stock'] == 1
    assert 'stock' not in spec.sentence_report(text, frozenset({'leverage'}))


def test_protected_content_is_not_reintroduced_to_style_checks():
    text = '# Leverage!\n\nUse `leverage!` from [Leverage!](https://example.org/a--b).\n\n“Leverage it!”\n'
    assert not {'stock', 'dash', 'bang'} & pids(text)
    view = spec.analysis_view(text)
    for span in preservation.protected_spans(text):
        assert not view[span.start:span.end].strip()
    assert len(view) == len(text)
    assert [i for i, c in enumerate(view) if c == '\n'] == [i for i, c in enumerate(text) if c == '\n']


def test_math_symbols_and_inequality_are_not_emoji_or_exclamations():
    text = 'For x ≥ 2, y ≤ 5 and √x ≠ ∞, use x != y. The ✓ marks a completed proof.'
    assert spec.n_exclaim_emoji(text) == 0
    assert 'bang' not in pids(text)
    assert spec.n_exclaim_emoji('Done! 🎉 👩‍💻 1️⃣') == 4
    assert spec.n_exclaim_emoji('A lone variation selector \ufe0f.') == 0


def test_short_list_items_do_not_create_a_staccato_run_across_bullets():
    assert 'staccato' not in pids('- Start here.\n- Check this.\n- Save it.\n- Finish now.')
    assert 'staccato' in pids('Start here. Check this. Save it. Finish now.')


def test_comma_splice_candidates_distinguish_introductory_clause():
    assert 'splice' not in pids('Because the build failed, we reran it.')
    assert 'splice' in pids('Because the build failed, we reran it, the tests passed.')


def test_long_list_sentence_is_visible_to_hybrid_screening():
    text = '- ' + ' '.join(['word'] * 26) + '.'
    assert 'len_sentence' in pids(text)
    assert spec.findings(text)[0]['start'] == 2


def test_sentence_blocks_and_word_counts_do_not_depend_on_profile():
    text = 'The finding may hold because the sample was small — replication is needed.'
    assert spec.analysis_view(text, 'general') == spec.analysis_view(text, 'academic')
    assert spec.findings(text, profile='general') == spec.findings(text, profile='academic')


def test_units_split_long_paragraph_without_cutting_protected_span():
    text = '# Topic\n\nFirst sentence has five words. We quote “one\n\ntwo” here. Another complete sentence follows.\n'
    parts = units.split_units(text, 6)
    assert units.join_units([part.text for part in parts], parts) == text
    assert sum(not part.frozen for part in parts) >= 2
    assert any('“one\n\ntwo”' in part.text for part in parts)
    assert all(text[part.start:part.end] == part.text for part in parts)
    assert all(part.section == '# Topic' for part in parts)


def test_oversized_single_sentence_remains_whole_instead_of_truncated():
    text = ' '.join(['word'] * 30) + '.'
    parts = units.split_units(text, 5)
    assert len(parts) == 1
    assert parts[0].text == text


def test_length_ratio_does_not_substitute_for_semantic_audit():
    source = spec.Source.of('we use tools.')
    assert spec.check('we use a collection of tools for the task.', source) == []
    assert spec.check('', source)
    long_source = spec.Source.of(' '.join(['word'] * 6001))
    assert spec.check(long_source.text, long_source) == []


def test_section_boundaries_are_respected_without_blank_lines():
    text = '# First\nFirst content.\n## Second\nSecond content.\n'
    parts = units.split_units(text)
    assert units.join_units([part.text for part in parts], parts) == text
    editable = [part for part in parts if not part.frozen]
    assert [(part.text, part.section) for part in editable] == [
        ('First content.\n', '# First'), ('Second content.\n', '## Second')]


SLOPPY = '''# The Future Of Remote Work

**Key point:** Our platform serves as a hub. In today's fast-paced world, it's not just a tool, it's a movement. The result? Faster teams. Moreover, it boasts **seamless** sync from onboarding to culture. Firstly, it helps. Secondly, it scales. Why does this matter? Because teams win. Each and every user loves it. As an AI language model, I can't verify that. At the end of the day, [Your Name] will decide (as noted earlier).
'''


def test_every_new_locator_finds_its_pattern_at_exact_offsets():
    rows = spec.findings(SLOPPY)
    found = {row['parameter_id'] for row in rows}
    assert {'heading_style', 'bold_leadin', 'bold_emphasis', 'copula_avoid', 'urgency_frame', 'negpar', 'setup_reveal',
            'rhetorical_question', 'transition_overuse', 'false_range', 'enumeration_scaffold', 'doublets', 'ai_disclosure',
            'cliche', 'placeholder', 'parenthetical', 'meta', 'stock'} <= found
    for row in rows:
        assert SLOPPY[row['start']:row['end']] == row['text']
    assert set(spec.HYBRID_IDS) == {p.id for p in battery.BATTERY if p.kind == 'hybrid'}


@pytest.mark.parametrize('text', [
    'Prices rose from 2019 to 2024.', 'We drove from London to Paris.', 'Sales grew from 10 to 20 units.'])
def test_real_ranges_are_not_false_range_candidates(text):
    assert 'false_range' not in pids(text)


def test_sentence_case_and_short_headings_are_not_flagged():
    assert 'heading_style' not in pids('# How we ship releases\n\nWe ship weekly.\n')
    assert 'heading_style' not in pids('# API\n\nIt works.\n')


def test_opener_repetition_needs_three_consecutive_sentences():
    assert 'opener_repetition' in pids('We test. We ship. We measure. Then we rest.')
    assert 'opener_repetition' not in pids('We test. We ship. Then we measure.')


def test_capped_keeps_document_order_per_parameter():
    rows = [{'parameter_id': 'stock', 'n': i} for i in range(9)] + [{'parameter_id': 'dash', 'n': 0}]
    kept = spec.capped(rows, 6)
    assert [r['n'] for r in kept if r['parameter_id'] == 'stock'] == list(range(6))
    assert any(r['parameter_id'] == 'dash' for r in kept)
