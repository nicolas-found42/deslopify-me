import pytest

import engine
from policy.evaluation import EvaluationError, answer_record, evaluate, text_hash


def clean_scores():
    return dict.fromkeys(engine.BY_ID, 0.99)


@pytest.mark.parametrize("pid", list(engine.BY_ID))
@pytest.mark.parametrize("profile", ["general", "academic"])
def test_every_single_failed_parameter_blocks_acceptance(pid, profile):
    scores = clean_scores()
    bar = engine.Config(profile=profile).bar()
    scores[pid] = bar(pid) - 0.001
    assert engine.mean(scores) > max(
        bar(p) for p in engine.BY_ID
    )  # a mean above every floor still cannot approve
    assert not engine.passes(scores, bar)


@pytest.mark.parametrize(
    "value", [None, True, "0.99", float("nan"), float("inf"), -0.01, 1.01]
)
def test_bad_evidence_never_counts_as_a_pass(value):
    scores = clean_scores()
    scores["voice"] = value
    assert not engine.passes(scores, engine.Config().bar())


def test_missing_extra_and_empty_scores_cannot_pass():
    scores = clean_scores()
    scores.pop("faithful")
    assert not engine.passes(scores, engine.Config().bar())
    assert not engine.passes({}, engine.Config().bar())
    assert not engine.passes({**clean_scores(), "bonus": 1.0}, engine.Config().bar())


@pytest.mark.parametrize(
    "options", [{"tolerance": 1}, {"threshold": 0.1}, {"faithful_min": 0.45}]
)
def test_configuration_cannot_weaken_mandatory_contract(options):
    with pytest.raises(ValueError):
        engine.Config(**options)


def test_fidelity_is_not_tradeable_for_style_in_ranking_or_archive():
    invalid, valid = clean_scores(), clean_scores()
    invalid["faithful"] = engine.BY_ID["faithful"].threshold - 0.01
    valid["stock"] = engine.BY_ID["stock"].threshold - 0.01
    bar = engine.Config().bar()
    assert engine.objective(valid, bar) < engine.objective(invalid, bar)
    archive = engine.Archive(bar, source="Source.")
    assert not archive.offer("Changed.", invalid, semantic_accepted=True)
    assert not archive.offer("Changed.", valid, semantic_accepted=False)


def test_smallest_acceptable_edit_beats_unnecessary_score_polishing():
    bar = engine.Config().bar()
    archive = engine.Archive(bar, source="The team uses tools.")
    assert archive.offer(
        "The team uses tools.",
        dict.fromkeys(engine.BY_ID, 0.81),
        semantic_accepted=True,
    )
    archive.offer(
        "Tools are used by the team for its work.",
        clean_scores(),
        semantic_accepted=True,
    )
    assert archive.best.text == "The team uses tools."


def test_pass_requires_bound_final_evidence_and_real_positive_floors():
    scores, floors = clean_scores(), {pid: 0.8 for pid in engine.BY_ID}
    kw = dict(
        candidate="Result.",
        policy="policy-v2",
        exact=True,
        semantic=True,
        repeated=True,
        final_verified=True,
    )
    assert evaluate(scores, floors, **kw).passed
    stale = evaluate(scores, floors, bound_hash=text_hash("Older result."), **kw)
    assert not stale.passed and "different candidate hash" in " ".join(stale.errors)
    floors["voice"] = 0
    assert not evaluate(scores, floors, **kw).passed


LEVELS = ("Unacceptable vocabulary", "Acceptable precise wording", "Clear throughout")


def score_answer(probs, expected, confidence=0.9):
    return {
        "type": "score",
        "score": expected,
        "confidence": confidence,
        "legend": dict(enumerate(LEVELS)),
        "probabilities": dict(enumerate(probs)),
    }


def record(raw):
    return answer_record(
        "plain", raw, kind="score", levels=LEVELS, acceptable_levels=(1, 2)
    )


def test_same_expectation_does_not_hide_mass_on_unacceptable_level():
    acceptable = record(score_answer([0, 1, 0], 1))
    risky = record(score_answer([0.5, 0, 0.5], 1))
    assert acceptable.expected_level == risky.expected_level
    assert acceptable.score == 1.0
    assert risky.score == 0.5
    assert risky.probabilities == {"0": 0.5, "1": 0.0, "2": 0.5}


def test_published_jev_rounding_is_supported_without_inflating_acceptance():
    # Official raw output: https://raw.githubusercontent.com/typesafe-ai/typesafe-public-examples/
    # pub-20261126-cfe720/cookbooks/entity_alignment/entity_alignment_cache.json
    observed = record(score_answer([0.81, 0.18, 0.01], 0.19))
    assert observed.expected_level == 0.19
    assert observed.score == pytest.approx(0.19)
    high_sum = record(score_answer([0.8, 0.2, 0.01], 0.21))
    assert high_sum.normalization["raw_probability_sum"] == pytest.approx(1.01)
    assert high_sum.score < 0.21
    low_sum = record(score_answer([0.8, 0.18, 0.01], 0.20))
    assert low_sum.score <= 0.19  # normalization of .99 cannot make acceptance easier


@pytest.mark.parametrize(
    "raw",
    [
        score_answer([0.6, 0.6, 0.2], 1),
        score_answer([True, 0, 0], 0),
        score_answer([-0.1, 0.9, 0.2], 1),
        score_answer([0, 1, 0], 0.1),
        score_answer([0, 1, 0], 1, confidence=None),
        {"type": "noul", "noul": 0.99},
    ],
)
def test_malformed_score_wire_cannot_be_approved(raw):
    with pytest.raises(EvaluationError):
        record(raw)


def test_score_levels_and_legend_must_match_manifest_exactly():
    raw = score_answer([0, 1, 0], 1)
    raw["legend"][1] = "Different rubric"
    with pytest.raises(EvaluationError):
        record(raw)
    raw = score_answer([0, 1, 0], 1)
    del raw["probabilities"][0]
    with pytest.raises(EvaluationError):
        record(raw)
