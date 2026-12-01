import asyncio
import json
from types import SimpleNamespace

import engine
import observe
from state import RunState
from test_engine_safety import Scorer, Writer


def events(path):
    return [json.loads(line) for line in (path / "events.jsonl").read_text().splitlines()]


def run(tmp_path, writer, **cfg):
    source = 'We leverage robust methods to study the sample.\n'
    st = RunState(cfg={}, source_text=source, out_dir=tmp_path)
    config = engine.Config(profile='academic', k=1, repair=False, tolerance=0, polish=0, contrast_share=0, **{'max_iters': 1, **cfg})
    asyncio.run(engine.run(config, st, Scorer(), writer, source))
    return st, events(tmp_path)


def test_a_run_records_each_try_jev_call_and_round_with_timings(tmp_path):
    st, ev = run(tmp_path, Writer('We use reliable methods to study the sample.\n'))
    kinds = [e["kind"] for e in ev]
    assert kinds[0] == "run_start" and kinds[-1] == "run_end"
    (t,) = [e for e in ev if e["kind"] == "try"]
    assert t["outcome"] == "scored" and t["fixed"] and not t["failing"]
    assert {"prepare", "queue", "writer", "audit", "score"} <= set(t["stages"])
    assert {e["op"] for e in ev if e["kind"] == "jev_call"} >= {"score", "audit"}
    r1 = next(e for e in ev if e["kind"] == "round" and e["iteration"] == 1)
    assert r1["outcomes"] == {"scored": 1} and r1["seconds"] >= 0 and r1["best_failing"] == {"u0": []}
    s = observe.summarize(ev)
    assert s["verdict"] == "valid" and s["writer_ok"] == 1 and s["parameters"] and not s["running"]


class RateLimitError(Exception):
    status_code = 429
    response = SimpleNamespace(headers={"retry-after": "30", "authorization": "Bearer secret", "set-cookie": "x"})


class Throttled:
    async def rewrite(self, prompt, temperature):
        raise RateLimitError("Too many requests")


def test_a_run_whose_writers_never_get_through_is_invalid_not_unchanged(tmp_path):
    st, ev = run(tmp_path, Throttled(), max_iters=3, dead_rounds=2, backoff=0)
    tries = [e for e in ev if e["kind"] == "try"]
    assert tries and all(t["outcome"] == "writer_transient" for t in tries)
    err = tries[0]["writer_error"]
    assert err["status"] == 429 and err["rate_headers"] == {"retry-after": "30"}  # allow-listed headers only
    assert "secret" not in (tmp_path / "events.jsonl").read_text()
    assert [e["streak"] for e in ev if e["kind"] == "writers_unreachable"] == [1, 2]
    s = observe.summarize(ev)
    assert s["verdict"] == "invalid" and s["writer_ok"] == 0
    assert any("does not measure" in r for r in s["reasons"])


def test_an_unparsable_reply_keeps_what_tells_a_cut_off_reply_from_a_malformed_one():
    e = engine.UnparsableReply('{"text": "half a sent', "length", 4000, 12.345)
    d = engine.error_details(e)
    assert d["finish_reason"] == "length" and d["raw_chars"] == 21 and d["tokens"] == 4000 and d["latency"] == 12.35
    assert d["kind"] == "other"


def test_report_renders_a_benchmark_directory(tmp_path):
    (tmp_path / "t1").mkdir()
    run(tmp_path / "t1", Writer('We use reliable methods to study the sample.\n'))
    view, summaries = observe.build(tmp_path)
    assert [n for n, _ in summaries] == ["t1"]
    from rich.console import Console
    console = Console(width=170, record=True, file=open("/dev/null", "w"))
    console.print(view)
    assert "VALID" in console.export_text()
