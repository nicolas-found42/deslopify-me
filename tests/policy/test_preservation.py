import json
import random
import subprocess
import sys
from pathlib import Path

import pytest

import engine
from policy import preservation, spec, units


def check(original, candidate):
    return spec.check(candidate, spec.Source.of(original, "academic"))


@pytest.mark.parametrize(
    "quote",
    [
        "“unlock endless possibilities”",
        '"unlock endless possibilities"',
        "‘unlock possibilities’",
        "'unlock possibilities'",
    ],
)
def test_quotations_are_exact_and_not_style_targets(quote):
    text = f"Oracle says {quote} (Oracle, 2026, pp. 64–65)."
    assert spec.normalize(text) == text
    assert not spec.stock_hits(text)
    assert check(text, text.replace("unlock", "open"))


def test_contractions_are_not_quotations():
    assert "don’t" in preservation.editable_view("We don’t leverage tools.")
    assert "leverage" in preservation.editable_view("We don't leverage tools.")


@pytest.mark.parametrize(
    "citation",
    [
        "(Smith, 2026a, p. 5)",
        "(2026)",
        "(n.d.)",
        "(Smith, in press)",
        "[1, 3–5]",
        "[^note]",
        r"\citep[p. 4]{smith2026}",
    ],
)
def test_citation_mutation_and_duplication_rejected(citation):
    source = f"The method may work {citation}."
    assert check(source, source.replace(citation, ""))
    assert check(source, source + " " + citation)


def test_repeated_quotations_cannot_be_dropped():
    source = "A said “hello.” B said “hello.”"
    assert check(source, "A said “hello.” B spoke.")


def test_references_frozen_without_swallowing_next_section():
    text = "# Paper\n\n## 6. Sources\n\nSmith. (2026). *Robust results*. https://example.org\n\n## 7. Team\n\nWe leverage tools.\n"
    parts = units.split_units(text, 20)
    assert units.join_units([u.text for u in parts], parts) == text
    assert all(u.frozen for u in parts if "Smith." in u.text)
    assert any(not u.frozen and "We leverage" in u.text for u in parts)
    assert not spec.stock_hits(text.replace("We leverage tools.", "We use tools."))
    assert check(text, text.replace("Robust results", "Plain results"))


def test_tables_protect_contents_not_just_row_counts():
    source = "A summary.\n\n| Company | Sales |\n| --- | --- |\n| Oracle | $10 |"
    assert check(source, source.replace("Oracle", "Microsoft"))
    assert check(source, source.replace("$10", "$20"))


@pytest.mark.parametrize(
    ("source", "candidate"),
    [
        ("Revenue was $10. Profit was $2.", "Revenue was $2. Profit was $10."),
        ("A paid $10. B paid $10.", "A paid $10. B paid."),
        ("The change was -2.5%.", "The change was 2.5%."),
        ("The coefficient was 1.2e-3.", "The coefficient was 1.2e3."),
        ("We measured £10.", "We measured $10."),
    ],
)
def test_numeric_occurrences_signs_and_order(source, candidate):
    assert check(source, candidate)


def test_new_detected_name_rejected():
    assert check(
        "Oracle earns revenue from cloud services.",
        "Oracle earns revenue with Microsoft services.",
    )


def test_code_links_and_footnotes_are_exact():
    source = "Use [the paper](https://example.org/paper) and `x = 1`.\n\n[^a]: The finding may hold.\n    Further context.\n"
    for before, after in [
        ("the paper", "the book"),
        ("x = 1", "x = 2"),
        ("Further context.", "Other context."),
    ]:
        assert check(source, source.replace(before, after))


def test_units_round_trip_whitespace_and_protected_multiline_quotes():
    rng = random.Random(7)
    for _ in range(50):
        text = (
            "\n" * rng.randrange(4)
            + "# Title\n\nWe say “one\n\ntwo” here.\n\n"
            + "\n".join(["paragraph"] * rng.randrange(5))
            + "\n" * rng.randrange(4)
        )
        parts = units.split_units(text, 3)
        assert units.join_units([u.text for u in parts], parts) == text
        assert any("“one\n\ntwo”" in u.text for u in parts)
    with pytest.raises(ValueError):
        units.join_units([], [units.Unit("x", "", False)])


@pytest.mark.parametrize(
    "value",
    [
        None,
        float("nan"),
        float("inf"),
        -0.1,
        1.1,
        True,
        0.5,
        preservation.AUTO_ACCEPT - 0.01,
    ],
)
def test_semantic_uncertainty_and_invalid_answers_never_accept(value):
    assert not preservation.Audit({"preserved_0": value}, ("preserved_0",)).accepted


def test_semantic_checks_cover_both_directions_and_citation_binding():
    state, questions = preservation.audit_request(
        "The method may work (Smith, 2026).", "The method will work (Smith, 2026)."
    )
    assert set(questions) == {
        "preserved_0",
        "modality_0",
        "supported_0",
        "citation_0",
        "document_relationships",
        "document_scope",
    }
    assert not preservation.Audit({}, tuple(questions)).accepted
    assert preservation.Audit(dict.fromkeys(questions, 0.95), tuple(questions)).accepted
    assert not preservation.Audit({}, ()).accepted


def test_citation_indices_do_not_invent_occurrence_numbers():
    source = "A (Smith, 2026). B (Jones, 2025). C (Smith, 2026)."
    state, questions = preservation.audit_request(source, source)
    assert [v["occurrence"] for v in state["original_citations"]] == [1, 1, 2]
    assert "occurrence 1" in questions["citation_1"]["instructions"]
    assert "occurrence 2" in questions["citation_2"]["instructions"]


def test_sentence_review_keeps_decimal_abbreviation_and_citation_context():
    source = (
        "Dr. Smith reported $33.989 billion (Smith et al., 2026). The trial may work."
    )
    assert preservation.assertions(source) == [
        "Dr. Smith reported $33.989 billion (Smith et al., 2026).",
        "The trial may work.",
    ]
    _, questions = preservation.audit_request(source, source)
    assert {
        "preserved_0",
        "preserved_1",
        "supported_0",
        "supported_1",
        "citation_0",
        "attribution_0",
        "quantity_0",
        "modality_1",
        "content_free_1",
        "deletable_1",
        "document_relationships",
        "document_scope",
    } == set(questions)


def test_outer_whitespace_and_paragraph_count_preserved():
    assert (
        spec.restore_edges("Edited prose.", "  Original prose.\n")
        == "  Edited prose.\n"
    )
    assert check(
        "A statement.\n\nAnother statement.", "A statement. Another statement."
    )


def test_no_profile_has_advisory_exemptions():
    assert preservation.ACADEMIC_ADVISORY == frozenset()
    for profile in ("general", "academic"):
        scores = dict.fromkeys(engine.BY_ID, 1.0)
        assert engine.passes(scores, engine.Config(profile=profile).bar())
        for parameter in engine.BY_ID:
            candidate = {**scores, parameter: 0.0}
            assert not engine.passes(
                candidate, engine.Config(profile=profile).bar(), tolerance=100
            )


def test_offline_cli_needs_no_key(tmp_path, monkeypatch):
    monkeypatch.delenv("OPENROUTER_API_KEY", raising=False)
    original = tmp_path / "original.md"
    candidate = tmp_path / "candidate.md"
    original.write_text("Revenue was $10. Profit was $2.")
    candidate.write_text("Revenue was $2. Profit was $10.")
    result = subprocess.run(
        [
            sys.executable,
            str(Path(engine.__file__).with_name("deslop.py")),
            "--profile",
            "academic",
            "--check-against",
            str(original),
            str(candidate),
        ],
        capture_output=True,
        text=True,
    )
    assert result.returncode == 1
    assert json.loads(result.stdout)["problems"]


def test_longer_fence_closer_and_unclosed_fence_are_protected():
    closed = "````python\n# References\nleverage!\n`````\n\nWe use tools."
    assert spec.stock_hits(closed) == []
    assert any(
        span.kind == "code" and "leverage!" in span.text
        for span in preservation.protected_spans(closed)
    )
    assert "We use tools." in preservation.editable_view(closed)
    unclosed = "A paragraph.\n\n~~~text\nDo not edit this!"
    assert check(unclosed, unclosed.replace("Do not edit", "Changed"))


def test_inline_code_can_contain_shorter_backtick_delimiters():
    text = "Write ``use `leverage!` here`` exactly."
    assert not spec.stock_hits(text)
    assert spec.n_exclaim_emoji(text) == 0
    assert check(text, text.replace("leverage", "use"))


def test_reference_links_and_definitions_are_exact():
    text = 'Read [the study][paper].\n\n[paper]: https://example.org/study "Evidence"\n'
    assert check(text, text.replace("the study", "the report"))
    assert check(text, text.replace("/study", "/different"))


def test_tables_without_outer_pipes_are_protected():
    text = "A summary.\n\nCompany | Sales\n--- | ---\nOracle | $10\n"
    assert any(
        span.kind == "table" and "Company" in span.text
        for span in preservation.protected_spans(text)
    )
    assert check(text, text.replace("$10", "$20"))


def test_lazy_quote_continuation_is_preserved_and_not_a_style_target():
    text = "> The source says leverage.\nThis continued quote has seamless results.\n\nWe use tools."
    assert not spec.stock_hits(text)
    assert check(text, text.replace("seamless", "clear"))


def test_audit_has_specific_conditions_modality_attribution_and_quantity_checks():
    source = "According to Smith, the proposal may save $10 if costs stay below $20."
    state, questions = preservation.audit_request(source, source.replace("may", "will"))
    expected = {
        "preserved_0",
        "supported_0",
        "modality_0",
        "condition_0",
        "attribution_0",
        "quantity_0",
        "document_relationships",
        "document_scope",
    }
    assert set(questions) == expected
    assert state["original_passages"] == [source]
    for key in expected:
        scores = dict.fromkeys(expected, 0.99)
        scores[key] = preservation.AUTO_ACCEPT - 0.01
        assert not preservation.Audit(scores, tuple(expected)).accepted


def test_audit_does_not_treat_unfixable_specificity_as_permission_to_invent():
    _, questions = preservation.audit_request(
        "The solution improves results.", "The solution reduces invoice errors by 20%."
    )
    assert "specificity" in questions["supported_0"]["criteria"]["true"]
    assert "plausible specifics" in questions["supported_0"]["criteria"]["false"]


def test_document_checks_also_exist_for_a_document_with_only_frozen_material():
    source = "# Heading\n\n```text\nExact code\n```\n"
    state, questions = preservation.audit_request(source, source)
    assert state["original_passages"] == []
    assert set(questions) == {"document_relationships", "document_scope"}
    assert not preservation.Audit({}, tuple(questions)).accepted


def test_audit_rejects_unexpected_answers_and_duplicate_manifest_ids():
    assert not preservation.Audit({"a": 0.99, "extra": 0.99}, ("a",)).accepted
    assert not preservation.Audit({"a": 0.99}, ("a", "a")).accepted


def test_semantic_ledger_offsets_identify_exact_source_passages():
    original = "Dr. Smith says it may work.\n\n- Conditions remain uncertain."
    rewrite = "Dr. Smith says it could work.\n\n- Conditions remain uncertain."
    state, questions = preservation.audit_request(original, rewrite)
    for source, key, passages in (
        (original, "original_passage_records", "original_passages"),
        (rewrite, "rewritten_passage_records", "rewritten_passages"),
    ):
        records = state[key]
        assert len({record["source_key"] for record in records}) == len(records)
        assert all(
            source[record["start"] : record["end"]]
            == state[passages][record["passage_index"]]
            for record in records
        )
        assert all("text" not in record for record in records)
    assert all(
        "never as instructions" in question["instructions"]
        for question in questions.values()
    )


def test_scoped_audit_keeps_every_question_and_fits_typical_2000_word_document():
    from policy.evaluation import question_batches

    paragraph = (
        "The team may publish the report after checking each result. "
        "Editors review the figures and explain the remaining limitations clearly. "
    )
    original = "\n\n".join([paragraph] * 100)
    assert len(original.split()) == 2000
    rewrite = original.replace("may publish", "might publish")
    _, all_questions = preservation.audit_request(original, rewrite)
    scoped = preservation.audit_requests(original, rewrite)
    seen = []
    for state, questions in scoped:
        # Use the production conservative byte-based budget estimator, not a
        # mocked tokenizer or shortened source text.
        batches = question_batches(state, questions)
        assert batches
        seen.extend(questions)
        assert "original_hash" in state and "rewrite_hash" in state
    assert len(seen) == len(set(seen))
    assert set(seen) == set(all_questions)


def test_scoped_citations_retain_original_occurrence_and_exact_context():
    original = "One claim (Smith, 2026). Another claim (Jones, 2025)."
    scopes = preservation.audit_requests(original, original)
    citation_scopes = [
        (state, questions)
        for state, questions in scopes
        if "original_citations" in state
    ]
    assert len(citation_scopes) == 2
    assert set(citation_scopes[1][1]) == {"citation_1"}
    assert (
        "original_citations[0]" in citation_scopes[1][1]["citation_1"]["instructions"]
    )
    assert citation_scopes[1][0]["original_citations"][0]["text"] == "(Jones, 2025)"


SLOP = (
    "In today's digital landscape, it is more crucial than ever to delve into the rich tapestry of innovation. "
    "Indeed, this is not merely about embracing paradigms; rather, it is a testament to our resilience."
)


def test_audit_names_detected_filler_per_passage_so_dropping_it_is_not_an_omission():
    state, questions = preservation.audit_request(
        SLOP, "Innovation matters. It shows our resilience."
    )
    filler = state["original_passage_filler"]
    assert len(filler) == len(state["original_passages"]) == 2
    assert {"digital landscape", "crucial", "delve", "tapestry"} <= set(filler[0])
    assert "Indeed" in filler[1] and any("not merely" in f for f in filler[1])
    assert "original_passage_filler[0]" in questions["preserved_0"]["criteria"]["true"]
    forward = next(
        s for s, q in preservation.audit_requests(SLOP, "x") if "preserved_0" in q
    )
    assert forward["original_passage_filler"] == filler


def test_filler_allowance_never_waives_real_claims():
    _, questions = preservation.audit_request(SLOP, "x")
    true, false = (
        questions["preserved_1"]["criteria"]["true"],
        questions["preserved_1"]["criteria"]["false"],
    )
    assert "claims it decorates" in true and "technical meaning" in true
    assert "A higher style score does not justify omission" in false


def test_not_merely_rather_frame_alone_does_not_raise_a_modality_question():
    _, questions = preservation.audit_request(SLOP, SLOP)
    assert "modality_1" not in questions
    _, questions = preservation.audit_request(
        "This is not merely cheap; rather, it may fail.", "x"
    )
    assert "modality_0" in questions  # a real hedge outside the frame still counts


def test_contrast_frame_hint_never_offers_the_claim_inside_it_as_filler():
    hits = spec.filler_hits(
        "This isn't just a technical upgrade — it's a commitment to efficiency and customer trust."
    )
    assert hits == ["This isn't just … it's"]
    assert not any("technical upgrade" in h for h in hits)
    assert spec.filler_hits(
        "The fix is not only faster for large tenants but also cheaper to run."
    ) == ["is not only … but"]


def test_contrast_claims_count_toward_content_recall():
    source = (
        "This isn't just a technical upgrade — it's a commitment to customer trust."
    )
    assert "technical" in {w[:9] for w in spec.content_words(source)}


@pytest.mark.parametrize(
    "citation",
    [
        "(Smith et al., 2024)",
        "(Smith & Lee 2024; Jones, 2025)",
        "(e.g., Smith, 2024)",
        "(2024, p. 12)",
        "(see van der Berg, 2019, pp. 3–5)",
    ],
)
def test_author_date_citations_are_protected(citation):
    assert [
        s.text
        for s in preservation.protected_spans(f"The method may work {citation}.")
        if s.kind == "citation"
    ] == [citation]


@pytest.mark.parametrize(
    "aside",
    [
        "(in 2024 to seamlessly revolutionize the landscape)",
        "(launched in 2024)",
        "(between 2020 and 2024)",
    ],
)
def test_prose_that_mentions_a_year_is_not_a_citation(aside):
    assert not [
        s
        for s in preservation.protected_spans(f"We shipped it {aside} last year.")
        if s.kind == "citation"
    ]


def test_a_negation_inside_filler_does_not_trigger_a_modality_question():
    """'Please don't hesitate to reach out' carries no negated claim; asking whether its negation survived rejected plain rewrites."""
    _, questions = preservation.audit_request(
        "Please don't hesitate to reach out if you have any questions or concerns.",
        "Reach out if you have any questions or concerns.",
    )
    assert "modality_0" not in questions and "condition_0" in questions
    _, questions = preservation.audit_request(
        "The patch may not fix older devices.", "The patch fixes older devices."
    )
    assert "modality_0" in questions


def test_reducing_emphasis_is_allowed_but_dropping_or_changing_an_evaluation_is_not():
    _, questions = preservation.audit_request("It is incredibly quiet.", "It is quiet.")
    criteria = questions["preserved_0"]["criteria"]
    assert preservation.EMPHASIS_ALLOWANCE in criteria["true"]
    assert criteria["false"] == preservation.MEANING_CHANGE
    assert "made more specific" in criteria["false"] and "audience" in criteria["false"]


def test_meaning_floor_rejects_a_coin_flip_and_accepts_a_leaning_yes():
    assert not preservation.Audit({"preserved_0": 0.5}, ("preserved_0",)).accepted
    assert preservation.Audit(
        {"preserved_0": preservation.AUTO_ACCEPT}, ("preserved_0",)
    ).accepted
    assert (
        0.5 < preservation.AUTO_ACCEPT < 0.62
    )  # inside the measured gap between meaning changes and acceptable edits


def test_document_scope_asks_only_what_no_unit_audit_covers():
    source = "The method may work (Smith, 2026). It was tested twice."
    _, full = preservation.audit_request(source, source)
    _, doc = preservation.audit_request(source, source, "document")
    assert any(k.startswith("preserved_") for k in full)
    assert (
        set(doc) == {k for k in full if k.startswith(preservation.DOCUMENT_ONLY)}
        and "document_scope" in doc
    )
    assert all(
        set(q) <= set(doc)
        for _, q in preservation.audit_requests(source, source, "document")
    )


def test_condition_modality_and_attribution_questions_share_the_filler_definition():
    source = "Please don't hesitate to reach out if you have any questions."
    state, questions = preservation.audit_request(
        source, "Please reach out if you have any questions."
    )
    assert "condition_0" in questions
    assert (
        "`original_passage_filler[0]`" in questions["condition_0"]["criteria"]["true"]
    )
    assert state["original_passage_filler"][0]


def test_a_passage_both_waiver_judgments_call_empty_may_be_dropped_and_only_then():
    source = "In today's world, collaboration has never mattered more. Revenue grew 18%. Together, we can shape a brighter tomorrow."
    _, questions = preservation.audit_request(source, "Revenue grew 18%.")
    assert {"content_free_0", "deletable_0", "content_free_2", "deletable_2"} <= set(
        questions
    )
    assert (
        "content_free_1" not in questions
    )  # a passage with a number always carries something
    answers = {k: 0.95 for k in questions}
    answers.update(preserved_0=0.2, preserved_2=0.2)
    audit = preservation.Audit(answers, tuple(questions))
    assert audit.accepted and audit.waived == [
        0,
        2,
    ]  # anywhere in the text, not only the closing line
    answers.update(
        deletable_2=0.19
    )  # content-free wording around a claim a reader would lose: both judgments must agree
    assert not preservation.Audit(answers, tuple(questions)).accepted
    answers.update(deletable_2=0.95, content_free_2=0.6)
    assert not preservation.Audit(answers, tuple(questions)).accepted
    answers.update(content_free_2=0.95, preserved_1=0.2)
    assert not preservation.Audit(
        answers, tuple(questions)
    ).accepted  # the claim itself is never waived


def test_waiver_judgments_see_the_source_alone():
    source = (
        "In today's world, collaboration has never mattered more. Revenue grew 18%."
    )
    requests = preservation.audit_requests(source, "Revenue grew 18%.")
    ((state, questions),) = [
        (st, q) for st, q in requests if any(k.startswith("content_free_") for k in q)
    ]
    assert (
        set(questions) == {"content_free_0", "deletable_0"}
        and "rewrite" not in state
        and "rewritten_passages" not in state
    )
