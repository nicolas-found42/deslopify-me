"""Chained Jev steps: the code that builds sentence-level candidates, and the engine paths that use the judge's answers."""

import asyncio
import json

import pytest

import chains
import engine
from policy import preservation
from policy.evaluation import EvaluationError
from state import RunState
from tests.support.engine import Scorer, Writer

SOURCE = "Moreover, we leverage robust methods to study the sample. The sample has 40 people.\n"
PLAIN = "We use reliable methods to study the sample. The sample has 40 people.\n"


# ----------------------------------------------------------------------------- code: variants, splicing, clauses, alignment
def test_variants_each_remove_one_kind_of_padding_and_never_repeat_the_sentence():
    v = chains.variants(
        "Additionally, training sessions played a pivotal role, highlighting the importance of support."
    )
    assert v["without_opening_transition"].startswith("Training sessions")
    assert (
        v["without_trailing_commentary"]
        == "Additionally, training sessions played a pivotal role."
    )
    assert "key role" in v["plain_words"]
    assert v["all_padding_removed"] == "Training sessions played a key role."
    assert v["deleted"] == ""
    assert (
        "Additionally, training sessions played a pivotal role, highlighting the importance of support."
        not in v.values()
    )


def test_an_allowed_term_is_not_swapped_for_a_plain_word():
    assert "plain_words" not in chains.variants(
        "Our robust estimator works.", frozenset({"robust"})
    )


def test_splice_replaces_or_removes_one_sentence_without_double_spaces():
    t = "One. Two is here. Three."
    assert chains.splice(t, 5, 17, "2 here.") == "One. 2 here. Three."
    assert chains.splice(t, 5, 17, "") == "One. Three."
    assert chains.splice(t, 18, 24, "") == "One. Two is here."


def test_clauses_merge_fragments_too_short_to_carry_a_claim():
    assert chains.clauses(
        "Despite its challenges, the initiative continues to thrive, highlighting strong leadership."
    ) == [
        "Despite its challenges",
        "the initiative continues to thrive",
        "highlighting strong leadership.",
    ]
    assert chains.clauses("It works.") == ["It works."]


def test_alternatives_line_up_sentences_one_to_one_across_archive_texts():
    alts = chains.alternatives(
        "A one. B two. C three.", ["A one. B 2. C three.", "A one. C three."]
    )
    assert [(a.index, a.text) for a in alts] == [
        (1, "B 2.")
    ]  # the text missing a sentence does not line up


def test_choice_option_names_describe_their_content():
    taken = set()
    assert (
        chains.slug("the initiative continues to thrive", taken)
        == "the_initiative_continues_to_thrive"
    )
    assert (
        chains.slug("the initiative continues to thrive", taken)
        == "the_initiative_continues_to_thrive_2"
    )


def test_answers_are_validated_never_read_as_no():
    with pytest.raises(EvaluationError):
        chains.noul({}, "keeps__deleted")
    with pytest.raises(EvaluationError):
        chains.choice(
            {"plainest": {"type": "choice", "probabilities": {"a": 0.5}}},
            "plainest",
            {"a": "", "b": ""},
        )


# ----------------------------------------------------------------------------- the engine paths
class ChainScorer(Scorer):
    """A fake judge with span diagnosis and chained steps. `policy(key, state)` answers each question."""

    def __init__(self, policy, **kw):
        super().__init__(**kw)
        self.policy = policy
        self.steps = []

    async def score(self, text, shuffle_seed=None):
        self.scored_texts.append(text)
        bad = "leverage" in text or "robust" in text
        return {
            p.id: (0.2 if bad and p.id == "stock" else 0.99)
            for p in engine.BATTERY
            if p.kind in engine.JEV_KINDS
        }, 0

    async def diagnose(self, text, failing, **kw):
        first = text.split(". ")[0] + "."
        return (
            [
                {
                    "parameter_id": "stock",
                    "start": 0,
                    "end": len(first),
                    "text": first,
                    "reason": "stock words",
                    "violation_probability": 0.9,
                }
            ]
            if "stock" in failing and "leverage" in first
            else []
        ), 0

    async def chain(self, state, questions):
        self.steps.append(sorted(questions))
        answers = {}
        for key, (kind, _) in questions.items():
            value = self.policy(key, state)
            answers[key] = (
                {"type": "noul", "noul": value}
                if kind == "noul"
                else {
                    "type": "choice",
                    "choice": max(value, key=value.get),
                    "confidence": 0.9,
                    "probabilities": value,
                }
            )
        return answers, 0


def keep_plain(key, state):
    if key.startswith("keeps__"):
        return 0.1 if key == "keeps__deleted" else 0.9
    if key == "plainest":
        return {
            name: (
                0.9
                if name == "all_padding_removed"
                else 0.1 / max(1, len(state["variants"]) - 1)
            )
            for name in state["variants"]
        }
    return {"defect_remains": 0.05, "claims_kept": 0.95, "any_missing": 0.1}.get(
        key, 0.1
    )


def chained_run(scorer, writer, tmp_path, **kw):
    st = RunState(cfg={}, source_text=SOURCE, out_dir=tmp_path)
    cfg = engine.Config(
        profile="general",
        k=3,
        max_iters=kw.pop("max_iters", 2),
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
        backoff=0.0,
        **kw,
    )
    result = asyncio.run(engine.run(cfg, st, scorer, writer, SOURCE))
    events = [
        json.loads(line)
        for line in (tmp_path / "events.jsonl").read_text().splitlines()
    ]
    return result, st, events


def test_a_code_built_variant_the_judge_picks_can_pass_without_any_writer_edit(
    tmp_path,
):
    scorer = ChainScorer(keep_plain)
    result, st, events = chained_run(
        scorer, Writer(SOURCE), tmp_path
    )  # the writer only ever returns the text unchanged
    assert st.success and result == PLAIN
    picked = [e for e in events if e["kind"] == "try" and e["focus"] == chains.SELECT]
    assert (
        picked
        and picked[0]["outcome"] == "scored"
        and picked[0]["target_parameter"] == "stock"
    )
    assert {"select", "screen"} <= {e["op"] for e in events if e["kind"] == "jev_call"}
    # A code-built try advances through the stages without adding a writer call.
    assert st.funnel["planned"] == sum(e["kind"] == "try" for e in events)
    assert st.funnel["written"] > st.funnel["tries"]
    assert st.funnel["scored"] == st.funnel["meaning_passed"] >= 1


def test_the_screen_drops_a_local_edit_that_still_shows_its_defect_before_the_audit(
    tmp_path,
):
    scorer = ChainScorer(
        lambda key, state: 0.9 if key == "defect_remains" else keep_plain(key, state)
    )
    result, st, events = chained_run(scorer, Writer(SOURCE), tmp_path, max_iters=1)
    tries = [e for e in events if e["kind"] == "try" and e["focus"] == chains.SELECT]
    assert tries and all(e["outcome"] == "screened" for e in tries)
    assert "audit" not in tries[0]["stages"]
    assert not st.success
    assert st.funnel["screened"] == len(tries)
    assert st.funnel["content_passed"] >= len(tries)
    assert st.funnel["meaning_passed"] == 0


def test_a_meaning_rejection_names_the_clause_the_edit_lost(tmp_path):
    class LosesTheNumber(ChainScorer):
        async def audit(self, original, text):
            _, questions = preservation.audit_request(original, text)
            return preservation.Audit(
                {
                    k: (
                        0.1
                        if k == "preserved_1" and "sample has 40" not in text
                        else 0.95
                    )
                    for k in questions
                },
                tuple(questions),
            ), 0

    calls = {"any_missing": 0}

    def policy(key, state):
        if key == "any_missing":
            calls["any_missing"] += 1
            return 0.9 if calls["any_missing"] == 1 else 0.1
        return keep_plain(key, state)

    scorer = LosesTheNumber(policy)
    _, _, events = chained_run(
        scorer,
        Writer("We use reliable methods to study 40 people.\n"),
        tmp_path,
        max_iters=1,
    )
    rejected = [e for e in events if e["kind"] == "try" and e["outcome"] == "semantic"]
    assert rejected and rejected[0]["lost_clauses"] == ["The sample has 40 people."]
    assert any(e["op"] == "lost_clause" for e in events if e["kind"] == "jev_call")


def test_a_stalled_unit_sends_its_one_sentence_edits_to_the_escalation_writer(tmp_path):
    never = ChainScorer(
        lambda key, state: 0.1 if key.startswith("keeps__") else keep_plain(key, state)
    )  # no variant ever kept
    strong = Writer("We use reliable methods to study the sample.")
    gens = {"team": Writer(SOURCE), "strong": strong}
    _, st, events = chained_run(
        never,
        gens,
        tmp_path,
        max_iters=4,
        escalate="strong",
        escalate_after=2,
        writers=["team"],
        patience=9,
    )
    local = [e for e in events if e["kind"] == "try" and e["focus"] == chains.LOCAL]
    assert all(e["model"] == "team" for e in local if e["iteration"] <= 2)
    assert any(e["model"] == "strong" for e in local if e["iteration"] > 2)
    assert st.success and st.text == PLAIN
    whole = [
        e
        for e in events
        if e["kind"] == "try"
        and e["focus"] not in (chains.LOCAL, chains.SELECT, chains.RECOMBINE)
    ]
    assert all(
        e["model"] == "team" for e in whole
    )  # the escalation writer is not in the normal rotation


def test_offline_scorers_without_chained_steps_keep_the_old_whole_text_tries(tmp_path):
    st = RunState(cfg={}, source_text=SOURCE, out_dir=tmp_path)
    cfg = engine.Config(
        profile="general",
        k=3,
        max_iters=1,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
    )
    asyncio.run(engine.run(cfg, st, Scorer(), Writer(PLAIN), SOURCE))
    focuses = {
        json.loads(line)["focus"]
        for line in (tmp_path / "events.jsonl").read_text().splitlines()
        if '"kind": "try"' in line
    }
    assert not focuses & {chains.LOCAL, chains.SELECT, chains.RECOMBINE}


def test_recombination_assembles_the_least_flagged_version_of_each_sentence(tmp_path):
    source = "Moreover, we leverage tools. Furthermore, we leverage data. The sample has 40 people.\n"
    fixed_first = (
        "We use tools. Furthermore, we leverage data. The sample has 40 people.\n"
    )
    fixed_second = (
        "Moreover, we leverage tools. We use data. The sample has 40 people.\n"
    )

    def policy(key, state):
        if key.startswith("keeps__"):
            return 0.1  # no code-built variant is offered, so only recombination can combine the two fixes
        if "__" in key and "sentences" in state:
            return 0.9 if "leverage" in state["sentences"][key.split("__")[0]] else 0.1
        return keep_plain(key, state)

    st = RunState(cfg={}, source_text=source, out_dir=tmp_path)
    cfg = engine.Config(
        profile="general",
        k=4,
        max_iters=3,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
        backoff=0.0,
        seed_rounds=1,
    )
    result = asyncio.run(
        engine.run(
            cfg,
            st,
            ChainScorer(policy),
            {"a": Writer(fixed_first), "b": Writer(fixed_second)},
            source,
        )
    )
    events = [
        json.loads(line)
        for line in (tmp_path / "events.jsonl").read_text().splitlines()
    ]
    combined = [
        e
        for e in events
        if e["kind"] == "try"
        and e["focus"] == chains.RECOMBINE
        and e["outcome"] == "scored"
    ]
    assert combined
    assert (
        st.success
        and result == "We use tools. We use data. The sample has 40 people.\n"
    )


def test_a_one_sentence_writer_deletes_a_hype_sentence_by_replying_delete(tmp_path):
    scorer = ChainScorer(
        lambda key, state: 0.1 if key.startswith("keeps__") else keep_plain(key, state)
    )  # no code-built variant offered
    result, st, events = chained_run(scorer, Writer("DELETE"), tmp_path)
    deleted = [
        e
        for e in events
        if e["kind"] == "try"
        and e["focus"] == chains.LOCAL
        and e["outcome"] == "scored"
    ]
    assert deleted and st.success and result == "The sample has 40 people.\n"
