import asyncio
import json
from types import SimpleNamespace

import engine
import observe
from state import RunState
from tests.support.engine import Scorer, Writer


def events(path):
    return [
        json.loads(line) for line in (path / "events.jsonl").read_text().splitlines()
    ]


def run(tmp_path, writer, **cfg):
    source = "We leverage robust methods to study the sample.\n"
    st = RunState(cfg={}, source_text=source, out_dir=tmp_path)
    config = engine.Config(
        profile="academic",
        k=1,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
        **{"max_iters": 1, **cfg},
    )
    asyncio.run(engine.run(config, st, Scorer(), writer, source))
    return st, events(tmp_path)


def test_a_run_records_each_try_jev_call_and_round_with_timings(tmp_path):
    st, ev = run(tmp_path, Writer("We use reliable methods to study the sample.\n"))
    kinds = [e["kind"] for e in ev]
    assert kinds[0] == "run_start" and kinds[-1] == "run_end"
    (t,) = [e for e in ev if e["kind"] == "try"]
    assert t["outcome"] == "scored" and t["fixed"] and not t["failing"]
    assert {"prepare", "queue", "writer", "audit", "score"} <= set(t["stages"])
    assert {e["op"] for e in ev if e["kind"] == "jev_call"} >= {"score", "audit"}
    r1 = next(e for e in ev if e["kind"] == "round" and e["iteration"] == 1)
    assert (
        r1["outcomes"] == {"scored": 1}
        and r1["seconds"] >= 0
        and r1["best_failing"] == {"u0": []}
    )
    s = observe.summarize(ev)
    assert (
        s["verdict"] == "valid"
        and s["writer_ok"] == 1
        and s["parameters"]
        and not s["running"]
    )


class RateLimitError(Exception):
    status_code = 429
    response = SimpleNamespace(
        headers={
            "retry-after": "0",
            "authorization": "Bearer secret",
            "set-cookie": "x",
        }
    )


class Throttled:
    async def rewrite(self, prompt, temperature):
        raise RateLimitError("Too many requests")


def test_a_run_whose_writers_never_get_through_is_invalid_not_unchanged(tmp_path):
    st, ev = run(tmp_path, Throttled(), max_iters=3, dead_rounds=2, backoff=0)
    tries = [e for e in ev if e["kind"] == "try"]
    assert tries and all(t["outcome"] == "writer_transient" for t in tries)
    err = tries[0]["writer_error"]
    assert err["status"] == 429 and err["rate_headers"] == {
        "retry-after": "0"
    }  # allow-listed headers only
    assert "secret" not in (tmp_path / "events.jsonl").read_text()
    assert [e["streak"] for e in ev if e["kind"] == "writers_unreachable"] == [1, 2]
    s = observe.summarize(ev)
    assert s["verdict"] == "invalid" and s["writer_ok"] == 0
    assert any("does not measure" in r for r in s["reasons"])


def test_an_unparsable_reply_keeps_what_tells_a_cut_off_reply_from_a_malformed_one():
    e = engine.UnparsableReply('{"text": "half a sent', "length", 4000, 12.345)
    d = engine.error_details(e)
    assert (
        d["finish_reason"] == "length"
        and d["raw_chars"] == 21
        and d["tokens"] == 4000
        and d["latency"] == 12.35
    )
    assert d["kind"] == "other"


def test_report_renders_a_benchmark_directory(tmp_path):
    (tmp_path / "t1").mkdir()
    run(tmp_path / "t1", Writer("We use reliable methods to study the sample.\n"))
    view, summaries = observe.build(tmp_path)
    assert [n for n, _ in summaries] == ["t1"]
    from rich.console import Console

    console = Console(width=170, record=True, file=open("/dev/null", "w"))
    console.print(view)
    assert "VALID" in console.export_text()


def test_copies_of_a_writer_each_keep_their_own_error_allowance():
    b = engine.Breaker(3, {"w": 5})
    assert not any(b.fail("w") for _ in range(14)) and b.fail(
        "w"
    )  # 3 per copy x 5 copies
    single = engine.Breaker(3)
    assert [single.fail("x") for _ in range(3)] == [False, False, True]


def test_retry_after_is_read_from_seconds_milliseconds_or_absent():
    def err(headers):
        return SimpleNamespace(response=SimpleNamespace(headers=headers))

    assert engine.retry_after_seconds(err({"retry-after": "59"})) == 59
    assert engine.retry_after_seconds(err({"retry-after-ms": "1500"})) == 1.5
    assert engine.retry_after_seconds(err({})) is None
    assert engine.retry_after_seconds(ValueError("no response")) is None


class ThrottledOnce:
    def __init__(self, text, wait="0.05"):
        self.text, self.wait, self.calls = text, wait, 0

    async def rewrite(self, prompt, temperature):
        self.calls += 1
        if self.calls == 1:
            e = RateLimitError("slow down")
            e.response = SimpleNamespace(headers={"retry-after": self.wait})
            raise e
        return self.text, "Simplified wording.", 0


def test_a_throttled_round_waits_as_asked_and_does_not_use_up_patience(tmp_path):
    st, ev = run(
        tmp_path,
        ThrottledOnce("We use reliable methods to study the sample.\n"),
        max_iters=3,
        patience=1,
        backoff=0,
    )
    (wait,) = [
        e for e in ev if e["kind"] in ("writers_unreachable", "writers_throttled")
    ]
    assert wait["retry_after"] == 0.05 and wait["wait"] == 0.05
    assert st.success  # round 2 got the writer through and the edit passed


class Fixability(Scorer):
    def __init__(self):
        super().__init__()
        self.fix_calls = 0

    async def fixability(self, text, failing):
        self.fix_calls += 1
        await asyncio.sleep(0.01)
        return {p: 0.5 for p in failing}, 0


def test_the_tries_of_a_round_share_one_fixability_request_per_parent(tmp_path):
    source = "We leverage robust methods to study the sample.\n"
    st = RunState(cfg={}, source_text=source, out_dir=tmp_path)
    scorer = Fixability()
    cfg = engine.Config(
        profile="academic",
        k=4,
        max_iters=1,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=1,
    )
    asyncio.run(
        engine.run(
            cfg,
            st,
            scorer,
            Writer("We leverage robust methods to study the samples.\n"),
            source,
        )
    )
    assert scorer.fix_calls == 1


def test_opencode_go_writers_run_without_reasoning():
    import providers

    (member,) = providers.resolve_members(["opencode-go:deepseek-v4.1-flash"])
    assert engine.writer_spec(member).extra_body == {"reasoning_effort": "none"}


def test_a_unit_may_drop_a_name_the_rest_of_the_document_keeps():
    from policy import spec

    memo = spec.Source.of("Let's make Q3 our best quarter yet!")
    assert any("Q3" in p for p in spec.check("Reach out with questions.", memo))
    from dataclasses import replace

    unit = replace(memo, elsewhere=frozenset({"Q3"}))
    assert not any(
        "names missing" in p for p in spec.check("Reach out with questions.", unit)
    )


def test_human_report_reads_a_direct_event_file_at_terminal_width(
    tmp_path, monkeypatch, capsys
):
    from rich.cells import cell_len

    events_path = tmp_path / "events.jsonl"
    long_end = "The full diagnostic is present."
    events_path.write_text(
        json.dumps(
            {
                "kind": "run_end",
                "t": 1,
                "status": "error",
                "outcome_code": "INCOMPLETE",
                "outcome": "A writer did not respond. " * 20 + long_end,
                "success": False,
                "cost_jev": 0.0123,
                "cost_gen": 0.0001,
            }
        )
        + "\n"
    )
    monkeypatch.setenv("COLUMNS", "38")
    assert observe.main(["report", str(events_path)]) == 0
    rendered = capsys.readouterr().out
    words = " ".join(rendered.split())
    assert "Outcome INCOMPLETE" in words and long_end in words, words
    assert "No writer calls were recorded." in words
    assert max(map(cell_len, rendered.splitlines())) <= 38

    assert observe.main(["report", str(events_path), "--json"]) == 0
    data = json.loads(capsys.readouterr().out)
    assert data[tmp_path.name]["outcome"].endswith(long_end)
