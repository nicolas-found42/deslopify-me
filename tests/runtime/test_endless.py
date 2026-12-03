"""Endless runs (the app): only a stop request ends them. No patience, budget, round or time limit, no giving up on
unreachable or skipped writers, and a final validation that does not pass reopens the search. A pass still ends the run."""

import asyncio

import engine
from policy import preservation
from state import RunState
from tests.support.engine import Scorer

SOURCE = "We leverage robust methods to study the sample."
PLAIN = "We use reliable methods to study the sample."


class StopAfter:
    """A writer that asks the run to stop after `calls` calls; until then it returns `text` or raises `error`."""

    def __init__(self, st, calls, text=SOURCE, error=None):
        self.st, self.limit, self.text, self.error, self.calls = (
            st,
            calls,
            text,
            error,
            0,
        )

    async def rewrite(self, prompt, temperature):
        self.calls += 1
        if self.calls >= self.limit:
            self.st.stop_requested = True
        if self.error is not None:
            raise self.error
        return self.text, "Edited.", 0


def endless(writer_factory, scorer=None, **kw):
    st = RunState(cfg={}, source_text=SOURCE)
    writer = writer_factory(st)
    cfg = engine.Config(
        profile="general",
        k=2,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
        backoff=0.0,
        max_rate_wait=0.0,
        endless=True,
        patience=2,
        dead_rounds=2,
        budget=None,
        **kw,
    )
    out = asyncio.run(engine.run(cfg, st, scorer or Scorer(), writer, SOURCE))
    return out, st, writer


def test_rounds_without_a_new_best_never_end_an_endless_run():
    out, st, writer = endless(
        lambda st: StopAfter(st, 20)
    )  # the writer never changes the text
    assert st.iteration > 2 * 2  # far past patience 2
    assert st.outcome.startswith("Stopped by you") and out == SOURCE


def test_new_round_clears_the_try_selection_before_a_writer_starts():
    selections = []

    class SelectTry(StopAfter):
        async def rewrite(self, prompt, temperature):
            if self.st.iteration == 1:
                self.st.spotlight = 0
            else:
                selections.append(self.st.spotlight)
            return await super().rewrite(prompt, temperature)

    _, state, _ = endless(lambda st: SelectTry(st, 4))
    assert state.iteration == 2
    assert selections == [None, None]


def test_unreachable_writers_do_not_end_an_endless_run():
    class RateLimitError(Exception):
        pass

    out, st, writer = endless(lambda st: StopAfter(st, 12, error=RateLimitError("429")))
    assert st.iteration > 2 and st.outcome.startswith("Stopped by you")
    assert "could not be reached" not in st.outcome


def test_skipped_writers_are_tried_again_in_an_endless_run():
    class Unauthorized(Exception):
        status_code = 401

    out, st, writer = endless(
        lambda st: StopAfter(st, 4, error=Unauthorized("bad key"))
    )
    assert writer.calls >= 4  # skipped after the first call, then tried again
    assert (
        st.outcome.startswith("Stopped by you")
        and "all writers were skipped" not in st.outcome
    )


def test_a_failed_final_validation_reopens_the_search_instead_of_ending():
    class FinalFailure(Scorer):
        async def audit(self, original, text):
            self.audit_calls += 1
            _, questions = preservation.audit_request(original, text)
            return preservation.Audit(
                dict.fromkeys(questions, 0.99 if self.audit_calls == 1 else 0.4),
                tuple(questions),
            ), 0

    scorer = FinalFailure()
    out, st, writer = endless(lambda st: StopAfter(st, 8, text=PLAIN), scorer)
    assert (
        scorer.audit_calls == 2
    )  # the try's audit, then one final document audit: the same assembled text is not re-validated
    assert writer.calls >= 8 and st.outcome.startswith("Stopped by you")


def test_a_passing_endless_run_still_ends_with_pass():
    out, st, writer = endless(lambda st: StopAfter(st, 999, text=PLAIN))
    assert st.success and out == PLAIN and st.outcome_code == "PASS"
