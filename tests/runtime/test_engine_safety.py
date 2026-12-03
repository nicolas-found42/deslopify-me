import asyncio
import re
from types import SimpleNamespace

import pytest

import engine
from policy import preservation
from state import RunState
from tests.support.engine import Scorer, Writer


def run(source, rewrite, scorer=None):
    st = RunState(cfg={}, source_text=source)
    scorer = scorer or Scorer()
    cfg = engine.Config(
        profile="academic",
        k=1,
        max_iters=1,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
    )
    result = asyncio.run(engine.run(cfg, st, scorer, Writer(rewrite), source))
    return result, st, scorer


def test_safe_edit_can_replace_source():
    source = "We leverage robust methods to study the sample.\n"
    rewrite = "We use reliable methods to study the sample.\n"
    result, st, scorer = run(source, rewrite)
    assert result == rewrite
    assert st.success
    assert scorer.audit_calls == 2  # candidate and assembled-document preservation
    assert st.final_validation["passed"]
    assert st.final_validation["candidate_hash"] == engine.text_hash(rewrite)


def test_high_style_and_whole_passage_fidelity_cannot_override_uncertain_claims():
    source = "We leverage robust tools. Software produces cash."
    candidate = "We use tools."
    result, st, scorer = run(source, candidate, Scorer(0.5))
    assert result == source
    assert not st.success
    assert st.funnel["semantic"] == 1


def test_quote_corruption_rejected_before_semantic_calls():
    source = "We leverage tools. Oracle says “unlock possibilities” (Oracle, 2026)."
    result, st, scorer = run(source, source.replace("unlock", "open"))
    assert result == source
    assert scorer.audit_calls == 0
    assert all("unlock possibilities" not in t for t in scorer.scored_texts)


def test_semantic_api_error_is_not_a_positive_answer():
    source = "We leverage robust methods to study the sample."
    result, st, scorer = run(
        source,
        "We use reliable methods to study the sample.",
        Scorer(error=RuntimeError("offline")),
    )
    assert result == source
    assert not st.success


def test_frozen_document_round_trip_has_no_model_calls():
    source = "\n# Sources\n\nSmith. (2026). *Robust results*.\n\n"
    result, st, scorer = run(source, "wrong")
    assert result == source
    assert not st.success
    assert st.outcome_code == "NO_EDITABLE_CONTENT"
    assert not scorer.scored_texts


@pytest.mark.parametrize("profile", ["general", "academic"])
def test_missing_semantic_audit_fails_closed_in_every_profile(profile):
    st = RunState(cfg={})
    with pytest.raises(TypeError):
        asyncio.run(
            engine.run(
                engine.Config(profile=profile), st, object(), Writer("x"), "Source."
            )
        )
    assert st.text == "Source."
    assert not st.success


@pytest.mark.parametrize("value", [None, -1, float("nan"), True])
def test_unknown_or_invalid_cost_is_not_treated_as_free(value):
    response = SimpleNamespace(
        raw_http_response=SimpleNamespace(json=lambda: {"usage": {"cost": value}})
    )
    with pytest.raises(engine.CostUnavailable):
        engine._cost(response)


@pytest.mark.parametrize("value", [None, "unknown", -1, float("inf"), True])
def test_writer_cost_errors_stop_accounting(value):
    with pytest.raises(engine.CostUnavailable):
        engine.writer_cost(value)


def test_writer_trimming_cannot_merge_paragraph_boundaries():
    source = "We leverage robust methods to study the sample.\n"
    result, st, scorer = run(source, "We use reliable methods to study the sample.")
    assert result.endswith("\n")
    assert st.success


def test_cli_failure_does_not_overwrite_existing_output(tmp_path, monkeypatch, capsys):
    import openai

    import deslop

    class FailedClient:
        def __init__(self, *args, **kwargs):
            pass

        async def __aenter__(self):
            raise RuntimeError("Synthetic connection failure")

        async def __aexit__(self, *args):
            pass

    monkeypatch.setenv("OPENROUTER_API_KEY", "offline-placeholder")
    monkeypatch.setattr(openai, "AsyncOpenAI", lambda **kwargs: SimpleNamespace())
    monkeypatch.setattr(engine, "JevScorer", FailedClient)
    source = tmp_path / "source.md"
    destination = tmp_path / "edited.md"
    source.write_text("An original statement.")
    destination.write_text("Keep this existing output.")
    code = deslop.main(
        [
            str(source),
            "-o",
            str(destination),
            "--profile",
            "academic",
            "--out-dir",
            str(tmp_path / "run"),
        ]
    )
    captured = capsys.readouterr()
    assert code == 1
    assert "Synthetic connection failure" in captured.err
    assert destination.read_text() == "Keep this existing output."
    assert not captured.out


def test_billing_failure_cancels_other_inflight_candidates():
    cancelled = []

    class ExpensiveFailure:
        async def rewrite(self, prompt, temperature):
            await asyncio.sleep(0.01)
            raise engine.CostUnavailable("Missing billing metadata")

    class Inflight:
        async def rewrite(self, prompt, temperature):
            try:
                await asyncio.sleep(10)
            except asyncio.CancelledError:
                cancelled.append(True)
                raise

    source = "We leverage robust methods to study the sample."
    st = RunState(cfg={}, source_text=source)
    cfg = engine.Config(
        profile="academic", k=2, max_iters=1, tolerance=0, contrast_share=0
    )
    with pytest.raises(engine.CostUnavailable):
        asyncio.run(
            engine.run(
                cfg,
                st,
                Scorer(),
                {"failure": ExpensiveFailure(), "inflight": Inflight()},
                source,
            )
        )
    assert cancelled
    assert st.text == source
    assert st.status == "error"


def test_sdk_probability_coercion_does_not_approve_malformed_answer():
    class Client:
        async def system_one(self, state, questions):
            raw = {
                "model": "offline",
                "answers": {k: {"type": "noul", "noul": True} for k in questions},
                "usage": {"cost": 0},
            }
            return SimpleNamespace(raw_http_response=SimpleNamespace(json=lambda: raw))

    scorer = object.__new__(engine.JevScorer)
    scorer.client = Client()
    scorer.request_dir = None
    scorer.request_number = 0
    with pytest.raises(engine.EvaluationError):
        asyncio.run(
            scorer.audit("The sample was measured.", "The sample was measured.")
        )


@pytest.mark.parametrize("profile", ["general", "academic"])
def test_all_profiles_reject_low_fidelity_before_archive_admission(profile):
    class LowFidelity(Scorer):
        async def audit(self, original, text):
            _, questions = preservation.audit_request(original, text)
            return preservation.Audit(
                dict.fromkeys(questions, engine.BY_ID["faithful"].threshold - 0.01),
                tuple(questions),
            ), 0

    source = "We leverage robust methods to study the sample."
    st = RunState(cfg={}, source_text=source)
    cfg = engine.Config(
        profile=profile, k=1, max_iters=1, repair=False, contrast_share=0
    )
    output = asyncio.run(
        engine.run(
            cfg,
            st,
            LowFidelity(),
            Writer("We use reliable methods to study the sample."),
            source,
        )
    )
    assert output == source
    assert not st.success
    assert (
        st.funnel["semantic"] == 1
    )  # faithful is the audit's weakest answer, so low fidelity is an audit rejection


def test_repeat_fidelity_failure_cannot_be_reclassified_as_confirmed():
    class Unstable(Scorer):
        calls = 0

        async def audit(self, original, text):
            self.calls += 1
            _, questions = preservation.audit_request(original, text)
            value = (
                0.99 if self.calls == 1 else engine.BY_ID["faithful"].threshold - 0.01
            )
            return preservation.Audit(
                dict.fromkeys(questions, value), tuple(questions)
            ), 0

    source = "We leverage robust methods to study the sample."
    output, st, _ = run(
        source, "We use reliable methods to study the sample.", Unstable()
    )
    assert output == source
    assert not st.success
    # the candidate's audit passes; the final verification audit of the assembled document fails
    assert (
        st.outcome_code == "FAIL"
        and not st.final_validation["attempted_validation"]["passed"]
    )


def test_failed_final_semantics_returns_original_with_correct_returned_hash():
    class FinalFailure(Scorer):
        async def audit(self, original, text):
            self.audit_calls += 1
            _, questions = preservation.audit_request(original, text)
            return preservation.Audit(
                dict.fromkeys(questions, 0.99 if self.audit_calls == 1 else 0.4),
                tuple(questions),
            ), 0

    source = "We leverage robust methods to study the sample."
    rewrite = "We use reliable methods to study the sample."
    output, st, _ = run(source, rewrite, FinalFailure())
    assert output == source and not st.success
    assert st.final_validation["candidate_hash"] == engine.text_hash(source)
    assert st.final_validation["attempted_candidate_hash"] == engine.text_hash(rewrite)
    assert not st.final_validation["attempted_validation"]["passed"]


def test_every_parameter_is_rechecked_on_the_whole_multisection_document():
    class ContextScorer(Scorer):
        contexts = []

        async def score_context(
            self, text, *, original, profile, allow, context, stage, shuffle_seed=None
        ):
            self.contexts.append((text, original, context, stage))
            scores, cost = await self.score(text, shuffle_seed)
            if stage in (
                "final_verification",
                "final_recheck",
            ):  # a real document-level defect reads low on every re-check
                scores["paragraph_uniformity"] = (
                    engine.BY_ID["paragraph_uniformity"].threshold - 0.01
                )  # cross-unit templating is not visible to a unit-only check
            return scores, cost

    class ContextWriter:
        async def rewrite(self, prompt, temperature):
            current = re.search(r"CURRENT TEXT:\n(.*?)\nCURRENT LENGTH:", prompt, re.S)[
                1
            ]
            return (
                current.replace("leverage robust", "use reliable"),
                "Simplified wording.",
                0,
            )

    source = "\n\n".join(
        f"We leverage robust methods to study the {ordinal} sample before comparing the results with the expected range."
        for ordinal in ("first", "second", "third")
    )
    st = RunState(cfg={}, source_text=source)
    scorer = ContextScorer()
    cfg = engine.Config(k=1, max_iters=1, unit_words=20, repair=False, contrast_share=0)
    output = asyncio.run(engine.run(cfg, st, scorer, ContextWriter(), source))
    assert st.n_units >= 3
    final = [entry for entry in scorer.contexts if entry[3] == "final_verification"]
    assert len(final) == 1
    assert final[0][0] == source.replace("leverage robust", "use reliable")
    assert final[0][1] == source and final[0][2]["scope"] == "document"
    assert not st.success and st.outcome_code == "FAIL"
    assert (
        st.scores["paragraph_uniformity"]
        == engine.BY_ID["paragraph_uniformity"].threshold - 0.01
    )
    assert (
        output == final[0][0]
    )  # meaning-preserving provisional edit, explicitly not certified


def test_custom_writer_system_gets_shared_preservation_contract(monkeypatch):
    import openai

    monkeypatch.setattr(openai, "AsyncOpenAI", lambda **kwargs: SimpleNamespace())
    writer = engine.ChatGenerator(
        "offline", "offline", system="Use clear prose.", profile="general"
    )
    assert "Use clear prose." in writer.system
    assert "MANDATORY PRESERVATION CONTRACT" in writer.system
    assert "degree of certainty" in writer.system


class DiagnosisScorer(Scorer):
    def __init__(self, error):
        super().__init__()
        self.diagnose_error = error
        self.diagnose_calls = 0

    async def diagnose(self, text, failing, **kw):
        self.diagnose_calls += 1
        if self.diagnose_error is not None:
            raise self.diagnose_error
        return [], 0


def diagnosed_run(scorer, source, rewrite):
    st = RunState(cfg={}, source_text=source)
    writer = Writer(rewrite)
    cfg = engine.Config(
        profile="general",
        k=3,
        max_iters=3,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
        backoff=0.0,
    )
    result = asyncio.run(engine.run(cfg, st, scorer, writer, source))
    return result, st, writer


def test_failed_span_diagnosis_does_not_block_the_writers():
    source = "We leverage robust methods to study the sample.\n"
    rewrite = "We use reliable methods to study the sample.\n"
    scorer = DiagnosisScorer(RuntimeError("transient 503 after SDK retries"))
    result, st, writer = diagnosed_run(scorer, source, rewrite)
    assert scorer.diagnose_calls >= 1
    assert writer.calls > 0
    assert st.success and result == rewrite
    assert "could not be reached" not in st.outcome


def test_failed_span_diagnosis_is_retried_rather_than_cached():
    class Flaky(DiagnosisScorer):
        async def diagnose(self, text, failing, **kw):
            self.diagnose_calls += 1
            if self.diagnose_calls == 1:
                raise RuntimeError("transient 503 after SDK retries")
            return [], 0

    source = "We leverage robust methods to study the sample.\n"
    scorer = Flaky(None)
    # The writer keeps the stock word, so the parent keeps failing and later tries ask for diagnosis again.
    _, st, writer = diagnosed_run(
        scorer, source, "We leverage robust methods to study this sample.\n"
    )
    assert scorer.diagnose_calls >= 2
    assert writer.calls > 0


def test_span_diagnosis_cost_failure_still_stops_the_run():
    source = "We leverage robust methods to study the sample.\n"
    scorer = DiagnosisScorer(engine.CostUnavailable("judge cost unavailable"))
    st = RunState(cfg={}, source_text=source)
    cfg = engine.Config(
        profile="general",
        k=3,
        max_iters=3,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
        backoff=0.0,
    )
    with pytest.raises(engine.CostUnavailable):
        asyncio.run(
            engine.run(
                cfg,
                st,
                scorer,
                Writer("We use reliable methods to study the sample.\n"),
                source,
            )
        )
    assert not st.success
    assert st.text == source


def test_typography_only_change_is_a_duplicate_not_an_improvement():
    """A writer that only swaps hyphens or quotes for look-alikes made no edit; judge noise must not crown it."""
    source = "We leverage cutting-edge methods; it's the team's plan.\n"
    lookalike = "We leverage cutting‑edge methods; it’s the team’s plan.\n"
    scorer = Scorer()
    result, st, scorer = run(source, lookalike, scorer)
    assert result == source
    assert st.funnel["duplicate"] == 1
    assert scorer.audit_calls == 0


def test_writer_sees_label_defect_and_fix_for_failing_and_fragile_parameters():
    bar = lambda pid: 0.8  # noqa: E731
    scores = {p.id: 0.99 for p in engine.BATTERY}
    scores["copula_avoid"] = 0.2
    scores["section_summary"] = (
        0.82  # passing the explicit .8 bar above, by less than the fragile margin
    )
    prompt = engine.build_prompt(
        "Our hub serves as a center.", scores, bar, [], "fix it"
    )
    p = engine.BY_ID["copula_avoid"]
    assert f"{p.label}: {p.criteria['true']} Fix: {p.fix}" in prompt
    assert "NEAR THE LINE" in prompt and engine.BY_ID["section_summary"].label in prompt
    assert (
        engine.RUBRIC_CONTEXT not in prompt
    )  # the scoring preamble is not repeated to writers


class NearFloor(Scorer):
    """Scores one parameter near its floor; readings follow the given sequence."""

    def __init__(self, pid, readings, **kw):
        super().__init__(**kw)
        self.pid, self.readings, self.calls = pid, list(readings), 0

    async def score(self, text, shuffle_seed=None):
        scores, cost = await super().score(text, shuffle_seed)
        if "leverage" not in text:
            scores[self.pid] = self.readings[min(self.calls, len(self.readings) - 1)]
            self.calls += 1
        return scores, cost


def test_recheck_merge_agrees_at_the_lower_reading_and_splits_go_to_the_median_of_three():
    assert engine.recheck_merge([0.82], 0.8) == (0.82, True)
    assert engine.recheck_merge([0.82, 0.84], 0.8) == (0.82, False)
    assert engine.recheck_merge([0.78, 0.76], 0.8) == (0.76, False)
    assert engine.recheck_merge([0.82, 0.78], 0.8)[1] is True
    assert engine.recheck_merge([0.82, 0.78, 0.81], 0.8) == (0.81, False)
    assert engine.recheck_merge([0.82, 0.78, 0.70], 0.8) == (0.78, False)


def test_a_lucky_near_floor_reading_does_not_pass_when_two_of_three_fail():
    source = "We leverage robust methods to study the sample."
    f = engine.BY_ID["puffery"].threshold
    scorer = NearFloor("puffery", [f + 0.02, f - 0.02, f - 0.03])
    output, st, _ = run(source, "We use reliable methods to study the sample.", scorer)
    assert not st.success  # the improved text may be returned, but never as a pass
    assert any("re-check failed on 1" in msg for _, msg, _ in st.logq)
    assert st.funnel["rechecks"] >= 2


def test_a_noisy_near_floor_failure_does_not_block_a_passing_try():
    source = "We leverage robust methods to study the sample.\n"
    rewrite = "We use reliable methods to study the sample.\n"
    f = engine.BY_ID["puffery"].threshold
    scorer = NearFloor("puffery", [f - 0.02, f + 0.03, f + 0.04])
    output, st, _ = run(source, rewrite, scorer)
    assert output == rewrite and st.success
    assert st.funnel["rechecks"] >= 2


def test_parameters_with_margin_are_not_re_asked():
    source = "We leverage robust methods to study the sample.\n"
    rewrite = "We use reliable methods to study the sample.\n"
    scorer = Scorer()
    output, st, _ = run(source, rewrite, scorer)
    assert st.success and st.funnel.get("rechecks", 0) == 0


def test_low_confidence_score_answer_is_re_asked_even_far_from_its_floor():
    from policy.evaluation import answer_record

    class Detailed(Scorer):
        async def score_detailed(
            self, text, *, original, profile, allow, context, stage, shuffle_seed
        ):
            scores, _ = await self.score(text, shuffle_seed)
            records = {}
            for pid, value in scores.items():
                p = engine.BY_ID[pid]
                if p.kind == "score":
                    levels = len(p.levels)
                    probs = {str(i): 0.0 for i in range(levels)}
                    probs[str(levels - 1)] = 1.0
                    raw = {
                        "type": "score",
                        "score": float(levels - 1),
                        "confidence": 0.3,
                        "probabilities": probs,
                        "legend": {str(i): level for i, level in enumerate(p.levels)},
                    }
                    records[pid] = answer_record(
                        pid,
                        raw,
                        kind="score",
                        levels=p.levels,
                        acceptable_levels=p.acceptable_levels,
                        candidate=text,
                        original=original,
                    )
                else:
                    records[pid] = answer_record(
                        pid,
                        {"type": "noul", "noul": value},
                        kind=p.kind,
                        candidate=text,
                        original=original,
                    )
            return records, 0

    source = "We leverage robust methods to study the sample.\n"
    rewrite = "We use reliable methods to study the sample.\n"
    output, st, _ = run(source, rewrite, Detailed())
    assert st.success
    assert st.funnel["rechecks"] >= 1  # plain was answered with confidence .3


def test_writer_guidance_cuts_hype_but_keeps_verdicts_rankings_and_claims():
    prompt = engine.SYSTEM_PROMPT
    assert "Cut the hype, never the verdict" in prompt
    assert "Rankings, comparisons and scope are claims" in prompt
    assert "Never make it more specific than the source" in prompt
    assert "not by swapping in a milder one" in prompt
    for p in engine.BATTERY:
        assert "or cut it" not in p.fix, (
            p.id
        )  # deleting the claim along with its slop is what the meaning audit rejects
    assert "keep an evaluation that is the point" in engine.BY_ID["puffery"].fix
    assert "keep the claim" in engine.BY_ID["urgency_frame"].fix
    assert "never a claim" in engine.BY_ID["throat"].fix


class NoisyDocumentAudit(Scorer):
    """Unit audits pass; over the whole document the passage questions answer low, as Jev did on the long memo."""

    def __init__(self):
        super().__init__()
        self.calls = []

    async def audit(self, original, text, scope="full"):
        self.calls.append((scope, "\n\n" in original))
        _, questions = preservation.audit_request(original, text, scope)
        whole = "\n\n" in original
        p = {
            k: (0.3 if whole and k.startswith("preserved_") else 0.95)
            for k in questions
        }
        return preservation.Audit(p, tuple(questions)), 0


def test_a_document_whose_units_passed_their_audits_is_audited_only_across_units():
    source = "We leverage robust methods to study the sample.\n\nWe leverage robust tools to measure it.\n"
    st = RunState(cfg={}, source_text=source)
    scorer = NoisyDocumentAudit()
    cfg = engine.Config(
        profile="academic",
        k=1,
        max_iters=2,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
        unit_words=8,
    )
    asyncio.run(
        engine.run(
            cfg,
            st,
            scorer,
            Writer("We use reliable methods to study the sample.\n"),
            source,
        )
    )
    assert st.n_units == 2
    document_audits = [scope for scope, whole in scorer.calls if whole]
    assert document_audits and set(document_audits) == {"document"}
    # Long memo: one unit improved, the other stuck. The improvement is kept instead of the whole text reverting.
    assert "Original retained" not in st.outcome and st.text.startswith(
        "We use reliable methods"
    ), st.outcome


def test_a_final_reading_that_contradicts_the_search_is_rechecked_however_low():
    class OutlierFinal(Scorer):
        readings = []

        async def score_context(
            self, text, *, original, profile, allow, context, stage, shuffle_seed=None
        ):
            scores, cost = await self.score(text, shuffle_seed)
            if stage in ("final_verification", "final_recheck"):
                floor = engine.BY_ID["positive_skew"].threshold
                scores["positive_skew"] = (
                    floor - 0.12 if stage == "final_verification" else floor + 0.07
                )
                self.readings.append(scores["positive_skew"])
            return scores, cost

    source = "We leverage robust methods to study the sample.\n"
    st = RunState(cfg={}, source_text=source)
    scorer = OutlierFinal()
    cfg = engine.Config(
        profile="academic",
        k=1,
        max_iters=1,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
    )
    asyncio.run(
        engine.run(
            cfg,
            st,
            scorer,
            Writer("We use reliable methods to study the sample.\n"),
            source,
        )
    )
    assert len(scorer.readings) == 3 and st.success, st.outcome


def test_one_noisy_near_floor_reading_of_the_final_document_does_not_fail_it():
    class NoisyFinal(Scorer):
        readings = []

        async def score_context(
            self, text, *, original, profile, allow, context, stage, shuffle_seed=None
        ):
            scores, cost = await self.score(text, shuffle_seed)
            if stage in ("final_verification", "final_recheck"):
                floor = engine.BY_ID["paragraph_uniformity"].threshold
                scores["paragraph_uniformity"] = (
                    floor - 0.04 if stage == "final_verification" else floor + 0.03
                )
                self.readings.append(scores["paragraph_uniformity"])
            return scores, cost

    source = "We leverage robust methods to study the sample.\n"
    st = RunState(cfg={}, source_text=source)
    scorer = NoisyFinal()
    cfg = engine.Config(
        profile="academic",
        k=1,
        max_iters=1,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
    )
    asyncio.run(
        engine.run(
            cfg,
            st,
            scorer,
            Writer("We use reliable methods to study the sample.\n"),
            source,
        )
    )
    assert len(scorer.readings) == 3  # a split goes to the median of three
    assert st.success, st.outcome


class OneNoisyAudit(Scorer):
    """The first audit of an edit reads one answer just under the floor; repeats read it clearly above."""

    def __init__(self, first=0.53):
        super().__init__()
        self.first, self.seen = first, {}

    async def audit(self, original, text):
        self.audit_calls += 1
        _, questions = preservation.audit_request(original, text)
        n = self.seen[text] = self.seen.get(text, 0) + 1
        p = dict.fromkeys(questions, 0.95)
        if original != text and n == 1:
            p[next(iter(questions))] = self.first
        return preservation.Audit(p, tuple(questions)), 0


def test_a_near_floor_audit_rejection_is_rechecked_before_it_bans_the_edit():
    result, st, scorer = run(
        "We leverage robust methods to study the sample.\n",
        "We use reliable methods to study the sample.\n",
        OneNoisyAudit(),
    )
    assert st.success and result.startswith("We use reliable")
    assert (
        scorer.seen["We use reliable methods to study the sample.\n"] >= 3
    )  # first reading, a split, the median of three


def test_a_clear_audit_rejection_is_not_rechecked():
    result, st, scorer = run(
        "We leverage robust methods to study the sample.\n",
        "We use reliable methods to study the sample.\n",
        OneNoisyAudit(first=0.2),
    )
    assert (
        not st.success
        and scorer.seen["We use reliable methods to study the sample.\n"] == 1
    )


def test_among_passing_texts_the_one_further_from_its_floors_ranks_first():
    bar = lambda pid: 0.5  # noqa: E731
    clear = {p.id: 0.9 for p in engine.BATTERY}
    close = {**clear, "puffery": 0.52}
    assert engine.objective(clear, bar) < engine.objective(close, bar)
    failing = {**clear, "puffery": 0.4}
    assert engine.objective(close, bar) < engine.objective(
        failing, bar
    )  # passing still beats failing


class CloseCall(Scorer):
    """The edit passes, with puffery just above its floor on every reading."""

    async def score(self, text, shuffle_seed=None):
        scores, cost = await super().score(text, shuffle_seed)
        if "leverage" not in text:
            scores["puffery"] = engine.BY_ID["puffery"].threshold + 0.02
        return scores, cost


def test_an_edited_unit_passing_near_a_floor_keeps_looking_for_margin_and_still_passes():
    source = "We leverage robust methods to study the sample.\n"
    st = RunState(cfg={}, source_text=source)
    writer = Writer("We use reliable methods to study the sample.\n")
    cfg = engine.Config(
        profile="academic",
        k=1,
        max_iters=6,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
        margin_rounds=2,
    )
    asyncio.run(engine.run(cfg, st, CloseCall(), writer, source))
    assert writer.calls >= 2 and any(
        "looking for margin" in msg for _, msg, _ in st.logq
    )
    assert st.success, st.outcome


def test_a_round_limit_during_the_margin_search_still_verifies_the_pass():
    source = "We leverage robust methods to study the sample.\n"
    result, st, _ = run(
        source, "We use reliable methods to study the sample.\n", CloseCall()
    )
    assert st.success and result.startswith("We use reliable"), st.outcome
