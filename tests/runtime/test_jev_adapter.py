import asyncio
from types import SimpleNamespace

import pytest

import engine
from policy import preservation
from policy.evaluation import ContextBudgetExceeded, EvaluationError, question_batches


class WireClient:
    """Exercise real SDK question construction and raw response adaptation without an API."""

    def __init__(self, transform=None):
        self.requests = []
        self.transform = transform

    async def system_one(self, state, questions):
        self.requests.append((state, questions))
        answers = {}
        for key, question in questions.items():
            q = question.model_dump()
            if q["type"] == "score":
                answers[key] = {
                    "type": "score",
                    "score": 1.0,
                    "confidence": 1.0,
                    "legend": {str(i): level for i, level in enumerate(q["criteria"])},
                    "probabilities": {
                        str(i): float(i == 1) for i in range(len(q["criteria"]))
                    },
                }
            else:
                # Style questions ask whether a defect is present (rubric 3.0); everything else asks whether it is acceptable.
                pid = key.split("__")[0]
                defect = pid in engine.BY_ID and engine.BY_ID[pid].kind in (
                    "jev",
                    "hybrid",
                )
                answers[key] = {"type": "noul", "noul": 0.01 if defect else 0.99}
        raw = {
            "model": engine.DEFAULT_JUDGE,
            "id": f"offline-{len(self.requests)}",
            "answers": answers,
            "usage": {"cost": 0},
        }
        if self.transform:
            self.transform(raw)
        return SimpleNamespace(raw_http_response=SimpleNamespace(json=lambda: raw))


def scorer(client):
    result = object.__new__(engine.JevScorer)
    result.client = client
    result.model = engine.DEFAULT_JUDGE
    result.request_dir = None
    result.request_number = 0
    result.max_request_tokens = 60000
    result.max_state_question_tokens = 30000
    result.served_models = set()
    result.response_ids = {}
    return result


def test_typed_scores_preserve_distribution_and_use_acceptable_mass():
    client = WireClient()
    records, cost = asyncio.run(
        scorer(client).score_detailed(
            "The sample was measured.", original="The sample was measured."
        )
    )
    assert set(records) == {p.id for p in engine.BATTERY if p.kind in engine.JEV_KINDS}
    assert (
        records["plain"].score == 1.0
    )  # expected ordinal 1 is not a normalized quality score .5
    assert records["plain"].expected_level == 1.0
    assert records["plain"].raw["probabilities"] == {"0": 0.0, "1": 1.0, "2": 0.0}
    assert records["plain"].candidate_hash == engine.text_hash(
        "The sample was measured."
    )
    assert records["plain"].model == engine.DEFAULT_JUDGE
    assert cost == 0


def test_allowed_term_policy_reaches_hybrid_judge_and_localizer():
    client = WireClient()
    asyncio.run(
        scorer(client).score_detailed(
            "We use Harness.", original="We use Harness.", allow=frozenset({"harness"})
        )
    )
    assert all(state["allowed_terms"] == ["harness"] for state, _ in client.requests)
    assert not any(
        "stock__occurrence" in key
        for _, questions in client.requests
        for key in questions
    )
    assert any(
        "stock" in questions for _, questions in client.requests
    )  # aggregate criterion still mandatory


def test_a_bad_occurrence_cannot_be_averaged_away_by_global_hybrid_score():
    def fail_occurrence(raw):
        for key, value in raw["answers"].items():
            if key.startswith("stock__occurrence"):
                value["noul"] = 0.9  # P(defect) for this occurrence

    records, _ = asyncio.run(
        scorer(WireClient(fail_occurrence)).score_detailed("We leverage methods.")
    )
    assert records["stock"].score == pytest.approx(0.1)
    assert records["stock"].raw["noul"] == 0.01
    assert records["stock"].evidence[0]["probability"] == pytest.approx(0.1)


def test_defect_questions_are_affirmative_and_scored_as_one_minus_p_defect():
    def defect_everywhere(raw):
        if "puffery" in raw["answers"]:
            raw["answers"]["puffery"]["noul"] = 0.97

    client = WireClient(defect_everywhere)
    records, _ = asyncio.run(
        scorer(client).score_detailed("Our groundbreaking tool changes everything.")
    )
    question = next(
        q["puffery"].model_dump() for _, q in client.requests if "puffery" in q
    )
    assert question["instructions"]["question"].startswith("Does the text")
    assert question["criteria"]["true"] == engine.BY_ID["puffery"].criteria["true"]
    assert records["puffery"].score == pytest.approx(0.03)
    assert records["puffery"].raw["noul"] == 0.97
    assert records["puffery"].normalization["polarity"] == "defect_present"
    assert records["plain"].score == 1.0  # Score keeps its acceptable-level polarity


def test_clean_framing_is_available_for_comparison_and_is_not_inverted():
    client = WireClient()
    s = scorer(client)
    s.framing = "clean"
    questions = s.questions()
    q = questions["puffery"].model_dump()
    assert q["instructions"]["question"].startswith("Is the text free of this defect")
    assert q["criteria"]["false"] == engine.BY_ID["puffery"].criteria["true"]
    assert not engine.inverted(engine.BY_ID["puffery"], "clean") and engine.inverted(
        engine.BY_ID["puffery"]
    )


def test_occurrence_questions_are_capped_and_rate_parameters_get_no_occurrence_questions():
    text = (
        " ".join(f"We leverage tool {i}." for i in range(12))
        + " Moreover, it works. Moreover, it scales. Moreover, it ships."
    )
    client = WireClient()
    asyncio.run(scorer(client).score_detailed(text))
    keys = [key for _, questions in client.requests for key in questions]
    assert sum(k.startswith("stock__occurrence") for k in keys) == engine.OCCURRENCE_CAP
    assert not any(k.startswith("transition_overuse__occurrence") for k in keys)
    rate_question = next(
        q["transition_overuse"].model_dump()
        for _, q in client.requests
        if "transition_overuse" in q
    )
    assert "frequency judgment" in rate_question["instructions"]["aggregation"]


@pytest.mark.parametrize(
    "mutate",
    [
        lambda raw: raw["answers"].pop(next(iter(raw["answers"]))),
        lambda raw: raw["answers"].update({"unknown": {"type": "noul", "noul": 0.99}}),
        lambda raw: raw["answers"].update({"voice": {"type": "noul", "noul": True}}),
        lambda raw: raw.update({"model": "typesafe/different-model"}),
    ],
)
def test_raw_response_contract_and_model_pin_are_mandatory(mutate):
    client = WireClient(mutate)
    with pytest.raises(EvaluationError):
        asyncio.run(scorer(client).score_detailed("The sample was measured."))
    assert (
        len(client.requests) <= 2
    )  # at most one request per question group: invalid output is not retried until lucky


def test_sdk_owns_retry_policy_and_adapter_does_not_retry_permanent_errors(monkeypatch):
    import typesafe_sdk

    captured = {}
    monkeypatch.setattr(
        typesafe_sdk,
        "AsyncTypeSafeClient",
        lambda **kw: captured.update(kw) or SimpleNamespace(),
    )
    engine.JevScorer("offline-placeholder")
    assert captured["retry"].max_retries == 2
    assert captured["retry"].timeout == 20

    class BadClient:
        calls = 0

        async def system_one(self, *args):
            self.calls += 1
            raise ValueError("permanent request schema error")

    client = BadClient()
    with pytest.raises(ValueError):
        asyncio.run(scorer(client).faithful("A.", "B."))
    assert client.calls == 1


def test_token_budget_splits_questions_without_truncating_evidence():
    state = {"text": "complete source evidence " * 30}
    questions = {
        f"q{i}": {"instructions": "check the passage " * 30} for i in range(12)
    }
    batches = question_batches(
        state, questions, max_request_tokens=1500, max_state_question_tokens=1500
    )
    assert len(batches) > 1
    assert [key for batch in batches for key in batch] == list(questions)
    with pytest.raises(ContextBudgetExceeded):
        question_batches(
            {"text": "x" * 100000}, questions, max_state_question_tokens=1000
        )


def test_real_serialized_final_questions_and_audit_fit_a_two_thousand_word_document():
    sentence = "The team records sample values each morning and compares the results with earlier measurements collected at the same outdoor location."
    document = "\n\n".join([" ".join([sentence] * 5) for _ in range(20)])
    assert len(document.split()) >= 2000
    client = WireClient()
    adapter = scorer(client)

    async def go():
        records, _ = await adapter.score_detailed(
            document,
            original=document,
            context={"scope": "document"},
            stage="final_verification",
        )
        audit, _ = await adapter.audit(document, document)
        return records, audit

    records, audit = asyncio.run(go())
    assert audit.accepted
    assert set(audit.expected) == set(preservation.audit_request(document, document)[1])
    assert set(records) == {p.id for p in engine.BATTERY if p.kind in engine.JEV_KINDS}
    assert all(len(questions) > 0 for _, questions in client.requests)
    # The adapter's own configured context budget has assessed the actual SDK
    # question objects for every request above. No text was removed to fit them.
    assert any(
        state.get("original") == document or state.get("rewrite") == document
        for state, _ in client.requests
    )


def test_overall_faithful_gate_shares_the_passage_audit_criteria():
    client = WireClient()
    asyncio.run(scorer(client).faithful("It is incredibly quiet.", "It is quiet."))
    state, questions = client.requests[-1]
    q = questions["q"].model_dump()
    assert q["criteria"] == preservation.preservation_criteria("`original_filler`")
    assert "incredibly" in state["original_filler"]


def test_standalone_style_questions_never_see_the_original():
    """With the original in state, Jev partly judged it instead of the text (throat 0.37-0.48 vs 0.96-0.97 without)."""
    client = WireClient()
    asyncio.run(
        scorer(client).score_detailed(
            "We use reliable tools.", original="Certainly! We leverage robust tools."
        )
    )
    for state, questions in client.requests:
        pids = {key.split("__")[0] for key in questions}
        if "original" in state:
            assert pids <= engine.SOURCE_RELATIVE
        else:
            assert not pids & engine.SOURCE_RELATIVE
    assert any("original" in state for state, _ in client.requests)


def test_only_whole_document_questions_see_the_document():
    """paragraph_uniformity is a property of the document: one paragraph alone read 0.99, the document 0.71-0.73."""
    client = WireClient()
    asyncio.run(
        scorer(client).score_detailed(
            "We use reliable tools.",
            original="We leverage robust tools.",
            context={
                "document": "We use reliable tools.\n\nThey fail without power.",
                "unit_index": 0,
            },
        )
    )
    for state, questions in client.requests:
        pids = {key.split("__")[0] for key in questions}
        if "document" in state["context"]:
            assert pids <= engine.DOCUMENT_CONTEXT
        else:
            assert not pids & engine.DOCUMENT_CONTEXT
    assert any("document" in state["context"] for state, _ in client.requests)


def test_generic_content_is_judged_against_its_source():
    assert {"generic_content", "positive_skew"} <= engine.SOURCE_RELATIVE
    q = engine.BY_ID["generic_content"].q
    assert "`original`" in q and "more generic" in q


def test_the_original_is_shown_in_the_same_view_as_the_text():
    """A masked text next to a raw original reads as names removed: the unchanged config docs input scored generic_content 0.13."""
    client = WireClient()
    source = "Call `ConfigLoader.load()` to read it."
    asyncio.run(
        scorer(client).score_detailed(
            source, original=source, context={"document": source + "\n\nMore."}
        )
    )
    for state, _ in client.requests:
        if "original" in state:
            assert (
                state["original"] == state["text"] and "`" not in state["original"]
            )  # same view either way
        if "document" in state["context"]:
            assert "`" not in state["context"]["document"]


def test_formatting_questions_see_markup_in_both_texts():
    """The analysis view blanks markup; formatting questions compare it, so they get spec.format_view of both texts."""
    client = WireClient()
    source = (
        "## Notes\n\n- **Faster builds:** We cut build times from 14 minutes to 6.\n"
    )
    asyncio.run(scorer(client).score_detailed(source, original=source))
    for state, questions in client.requests:
        pids = {key.split("__")[0] for key in questions}
        if pids & engine.MARKUP_VISIBLE:
            assert (
                pids <= engine.MARKUP_VISIBLE and "**Faster builds:**" in state["text"]
            )
            if "original" in state:
                assert "**Faster builds:**" in state["original"]
        else:
            assert "**" not in state["text"]
    assert any(
        {key.split("__")[0] for key in q} & engine.FORMAT_RELATIVE
        for _, q in client.requests
    )
    assert any(
        "paragraph_uniformity" in q and "**" in state["text"]
        for state, q in client.requests
    )


def test_heading_style_is_decided_in_code_when_the_headings_are_the_sources():
    """The rewrite cannot change headings, and the judge scored the source's own heading (0.54 as is, 0.53 with one added)."""
    client = WireClient()
    source = "## Overview\n\nThe loader reads files quickly.\n"
    records, _ = asyncio.run(
        scorer(client).score_detailed(
            "## Overview\n\nThe loader reads files.\n", original=source
        )
    )
    assert (
        records["heading_style"].score == 1.0
        and records["heading_style"].model == "code"
    )
    assert not any(
        key.split("__")[0] == "heading_style" for _, q in client.requests for key in q
    )
    client = WireClient()
    records, _ = asyncio.run(
        scorer(client).score_detailed(
            "## Overview\n\n## Usage\n\nThe loader reads files.\n", original=source
        )
    )
    assert any(
        key.split("__")[0] == "heading_style" for _, q in client.requests for key in q
    )  # a changed heading is judged
