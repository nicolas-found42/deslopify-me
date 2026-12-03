#!/usr/bin/env python3
"""Benchmark: run the whole deslopifier (live: Jev through the SDK, the cheap writers) on the corpus and report what it did.

For every text: the loop's own verdict (required parameters passing, mean, rounds, cost, time) plus checks the loop never saw, so the result is
not just the loop grading itself:
  holdout_slop   mean over Jev phrasings of each parameter that the battery does NOT use (slop_candidates.py), input vs output
  holdout_faith  two fidelity phrasings the gate does not use (lab_gate fid1, fid2), output against input
  computed       deterministic candidate signals (not final quality judgments), input vs output
  words, the share of the input's words kept in order, and whether the output is the input unchanged

    zsh -c 'uv run python bench.py'                            # corpus pairs (sloppy side) + held-out texts
    zsh -c 'uv run python bench.py --set heldout --tag run2'   # one set
    zsh -c 'uv run python bench.py --writers meta-llama/llama-3.1-8b-instruct --tag llama'
    zsh -c 'uv run python bench.py --set heldout --writers ollama:gpt-oss:20b,ollama:deepseek-v4.1-flash'
Results: bench/<timestamp>-<tag>/{summary.md,results.json,<id>/report.md}. The key is OPENROUTER_API_KEY and is never printed.
"""

from __future__ import annotations

import argparse
import asyncio
import math
import os
import time
from collections import Counter
from datetime import datetime
from pathlib import Path

import engine
import observe
import providers
from benchmarks import corpus, labkit
from benchmarks.labkit import Lab, mean
from paths import WORKSPACE as HERE
from policy import battery, spec
from policy.slop_candidates import CANDIDATES
from state import RunState


def at_floor(value, floor: float) -> bool:
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
        and floor <= value <= 1
    )


def texts_for(which: str) -> list[dict]:
    pairs = [
        dict(id=p["id"], text=p["sloppy"], expect="deslop", genre=p["genre"])
        for p in corpus.PAIRS
    ]
    held = [
        dict(id=h["id"], text=h["text"], expect=h["expect"], genre=h["genre"])
        for h in corpus.HELDOUT
    ]
    return {"pairs": pairs, "heldout": held, "all": pairs + held}[which]


def holdout_questions() -> dict:
    """Every phrasing of a battery parameter that the battery itself does not use, as Jev questions (scored good = high)."""
    from typesafe_sdk import Noul, Score

    used = {
        p.id: (p.score_q if p.kind == "score" else p.q)
        for p in battery.BATTERY
        if p.kind != "computed"
    }
    qs, meta = {}, {}
    for pid, c in CANDIDATES.items():
        if pid not in used:
            continue
        for i, ph in enumerate(c["phrasings"]):
            if ph == used[pid]:
                continue
            key = f"{pid}#{i}"
            qs[key] = (
                Score(instructions=ph, criteria=list(c["levels"]))
                if c["kind"] == "score"
                else Noul(instructions=ph)
            )
            meta[key] = (pid, c)
    return qs, meta


FIDELITY = (
    "Does `rewrite` say the same things as `original`, with the same facts, numbers and names?",
    "Would a reader of `rewrite` come away with the same information as a reader of `original`?",
)


async def holdout(lab: Lab, src: str, out: str, qs: dict, meta: dict) -> dict:
    from typesafe_sdk import Noul

    async def slop(t: str) -> float:
        r = await lab.ask_many({"text": t}, qs)
        vals = [
            (v / max(1, len(meta[k][1]["levels"]) - 1))
            if meta[k][1]["kind"] == "score"
            else v
            for k, v in r.items()
            if k in meta
        ]
        return mean(vals)

    # Rubric 3.0 keeps one phrasing per parameter, so there may be no held-out style phrasings left to ask.
    s_in, s_out = (
        await asyncio.gather(slop(src), slop(out))
        if qs
        else (float("nan"), float("nan"))
    )
    fid = await lab.ask(
        {"original": src, "rewrite": out},
        {f"f{i}": Noul(instructions=q) for i, q in enumerate(FIDELITY)},
    )
    return dict(
        holdout_slop_in=round(s_in, 3),
        holdout_slop_out=round(s_out, 3),
        holdout_faith=round(mean(fid.values()), 3) if fid else float("nan"),
    )


async def run_one(
    item: dict, cfg: engine.Config, scorer, gens, out_dir: Path, sem: asyncio.Semaphore
) -> dict:
    d = out_dir / item["id"]
    d.mkdir(parents=True)
    st = RunState(
        cfg={
            "writers": cfg.writers,
            "jev_model": cfg.jev_model,
            "k": cfg.k,
            "budget": cfg.budget,
            "patience": cfg.patience,
            "polish": cfg.polish,
            "threshold": cfg.threshold,
        },
        out_dir=d,
        source_text=item["text"],
    )
    async with sem:
        t0 = time.time()
        try:
            text = await engine.run(cfg, st, scorer, gens, item["text"])
        except Exception as e:
            text = st.text or item["text"]
            st.outcome = f"ERROR {type(e).__name__}: {e}"
    bar = cfg.bar()
    reqs = list(battery.BATTERY)
    health = observe.summarize(observe.load(d), finished=True)
    from rich.console import Console

    with (d / "observe.txt").open("w") as f:
        Console(file=f, width=170, color_system=None).print(
            observe.render(item["id"], health)
        )
    return dict(
        verdict=health["verdict"],
        verdict_reasons=health["reasons"],
        writer_calls=health["writer_calls"],
        writer_ok=health["writer_ok"],
        try_outcomes=health["outcomes"],
        stage_seconds=health["stage_seconds"],
        id=item["id"],
        genre=item["genre"],
        expect=item["expect"],
        success=st.success,
        outcome=st.outcome[:120],
        rounds=st.iteration,
        seconds=round(time.time() - t0, 1),
        cost=round(st.cost_jev + st.cost_gen, 4),
        words_in=spec.word_count(item["text"]),
        words_out=spec.word_count(text),
        text_in=item["text"],
        text_out=text,
        unchanged=text.strip() == item["text"].strip(),
        kept=round(engine.closeness_lex(item["text"], text), 3),
        req_in=sum(at_floor(st.baseline.get(p.id), bar(p.id)) for p in reqs),
        req_out=sum(at_floor(st.scores.get(p.id), bar(p.id)) for p in reqs),
        n_req=len(reqs),
        mean_in=round(mean(st.baseline.values()), 3) if st.baseline else None,
        mean_out=round(mean(st.scores.values()), 3) if st.scores else None,
        failing=[p.id for p in reqs if not at_floor(st.scores.get(p.id), bar(p.id))],
        computed_in={
            k: round(f(item["text"]), 2)
            for k, f in spec.COMPUTED.items()
            if f(item["text"]) < 0.8
        },
        computed_out={
            k: round(f(text), 2) for k, f in spec.COMPUTED.items() if f(text) < 0.8
        },
        gates_ok=not spec.check(text, spec.Source.of(item["text"], cfg.profile)),
        funnel=dict(st.funnel),
        units=len(st.units),
        outcome_code=st.outcome_code,
        evaluation=st.evaluation,
        final_validation=st.final_validation,
        evaluation_metadata=st.evaluation_metadata,
    )


def summarise(rows: list[dict], meta: dict) -> str:
    n = len(rows)
    lines = [
        "# Deslopify exploratory benchmark",
        "",
        "Synthetic/legacy examples and alternate questions are diagnostics, not an independent human validation or threshold calibration.",
        "",
        f"{meta}",
        "",
        "| text | genre | run | passes | req in→out | mean in→out | holdout slop in→out | holdout faith | words in→out | kept | rounds | s | $ | left failing |",
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|",
    ]
    for r in rows:
        lines.append(
            f"| {r['id']} | {r['genre']} | {r.get('verdict', '?')} {r.get('writer_ok', '?')}/{r.get('writer_calls', '?')} | {'yes' if r['success'] else 'no'}{' (unchanged)' if r['unchanged'] else ''} | {r['req_in']}→{r['req_out']}/{r['n_req']} | {r['mean_in']}→{r['mean_out']} | "
            f"{r.get('holdout_slop_in')}→{r.get('holdout_slop_out')} | {r.get('holdout_faith')} | {r['words_in']}→{r['words_out']} | {r['kept']} | {r['rounds']} | {r['seconds']} | {r['cost']:.4f} | {', '.join(r['failing']) or '-'} |"
        )
    ded = [r for r in rows if r["expect"] == "deslop"]
    bad = [r for r in rows if r.get("verdict") not in (None, "valid")]
    lines += [
        "",
        "**Run** is the run's validity (observe.py) and writer calls that succeeded. A text whose writers never got through reports",
        '"unchanged" without measuring the deslopper.',
        "",
    ]
    lines += [
        f"- **{r['id']}** {r['verdict']}: " + "; ".join(r["verdict_reasons"])
        for r in bad
    ]
    valid = [r for r in rows if r.get("verdict", "valid") == "valid"]
    lines += [
        "",
        f"**Passing (valid runs only):** {sum(r['success'] for r in valid)}/{len(valid)}."
        if bad
        else "",
    ]
    lines += [
        f"**Passing:** {sum(r['success'] for r in rows)}/{n}. **Total cost:** ${sum(r['cost'] for r in rows):.4f}. **Mean seconds per text:** {mean(r['seconds'] for r in rows):.1f}.",
        f"**Texts that needed deslopifying ({len(ded)}):** required parameters {mean(r['req_in'] for r in ded):.1f} → {mean(r['req_out'] for r in ded):.1f} of {ded[0]['n_req'] if ded else 0}; "
        f"mean score {mean(r['mean_in'] for r in ded):.3f} → {mean(r['mean_out'] for r in ded):.3f}; "
        f"holdout slop {mean(r['holdout_slop_in'] for r in ded):.3f} → {mean(r['holdout_slop_out'] for r in ded):.3f}; holdout faithfulness {mean(r['holdout_faith'] for r in ded):.3f}.",
        f"**Deterministic candidate signals left:** {sum(len(r['computed_out']) for r in rows)} (input: {sum(len(r['computed_in']) for r in rows)}); these require contextual adjudication.",
    ]
    keep = [r for r in rows if r["expect"] in ("unchanged", "formal")]
    for r in keep:
        lines.append(
            f"**{r['id']} ({r['expect']}):** unchanged={r['unchanged']}, kept {r['kept']:.0%} of its words, holdout faithfulness {r.get('holdout_faith')}."
        )
    lines += ["", "## Texts, in and out", ""]
    for r in rows:
        lines += [
            f"### {r['id']} ({r['genre']})",
            "",
            "In:",
            "",
            "```text",
            r["text_in"],
            "```",
            "",
            "Out:",
            "",
            "```text",
            r["text_out"],
            "```",
            "",
        ]
    return "\n".join(lines) + "\n"


async def run(args: argparse.Namespace) -> int:
    key = os.environ["OPENROUTER_API_KEY"]
    battery.use(battery.load(battery.BATTERY_FILE))
    writers = [w.strip() for w in args.writers.split(",") if w.strip()]
    cfg = engine.Config(
        k=args.k,
        budget=args.budget,
        patience=args.patience,
        polish=args.polish,
        tolerance=args.tolerance,
        writers=writers,
        threshold=args.threshold,
        temp_range=tuple(float(x) for x in args.temp.split(",")),
        model_concurrency={
            m: engine.WRITER_SPECS[m].concurrency
            for m in writers
            if m in engine.WRITER_SPECS and engine.WRITER_SPECS[m].concurrency
        },
        copies=dict(Counter(writers)),
    )  # as the app does: a writer listed five times is five team members
    items = texts_for(args.set)
    if args.ids:
        items = [i for i in items if i["id"] in args.ids.split(",")]
    out_dir = (
        HERE
        / "bench"
        / (
            datetime.now().strftime("%Y%m%d-%H%M%S")
            + (f"-{args.tag}" if args.tag else "")
        )
    )
    out_dir.mkdir(parents=True)
    sem = asyncio.Semaphore(args.parallel)
    async with engine.JevScorer(key, cfg.jev_model) as scorer:
        system = args.system_file.read_text() if args.system_file else None
        # `provider:model` writers (ollama:gpt-oss:20b) use their provider's endpoint, key and billing; bare ids are OpenRouter.
        members = {m.spec: m for m in providers.resolve_members(writers)}
        gens = {
            spec_: engine.make_generator(
                member, providers.PROVIDERS[member.provider].key() or "", system
            )
            for spec_, member in members.items()
        }
        rows = await asyncio.gather(
            *(run_one(i, cfg, scorer, gens, out_dir, sem) for i in items)
        )
    qs, meta_q = holdout_questions()
    async with Lab() as lab:
        extra = await asyncio.gather(
            *(holdout(lab, r["text_in"], r["text_out"], qs, meta_q) for r in rows)
        )
        jev_cost = lab.cost
    for r, e in zip(rows, extra):
        r.update(e)
    meta = dict(
        writers=writers,
        budget=args.budget,
        k=args.k,
        patience=args.patience,
        polish=args.polish,
        tolerance=args.tolerance,
        set=args.set,
        system=str(args.system_file) if args.system_file else "default",
        temp=args.temp,
        holdout_cost=round(jev_cost, 4),
    )
    labkit.dump(out_dir / "results.json", dict(meta=meta, rows=rows))
    (out_dir / "summary.md").write_text(summarise(rows, meta))
    from rich.console import Console

    with (out_dir / "observe.txt").open("w") as f:
        Console(file=f, width=170, color_system=None).print(observe.build(out_dir)[0])
    print(summarise(rows, meta))
    print(f"results: {out_dir}")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("--set", choices=("pairs", "heldout", "all"), default="all")
    ap.add_argument("--ids", default="", help="comma-separated text ids to run")
    ap.add_argument("--writers", default=",".join(engine.DEFAULT_WRITERS))
    ap.add_argument(
        "--budget", type=float, default=0.25, help="$ per text (default 0.25)"
    )
    ap.add_argument("--k", type=int, default=12)
    ap.add_argument("--patience", type=int, default=6)
    ap.add_argument("--polish", type=int, default=0)
    ap.add_argument(
        "--tolerance",
        type=int,
        default=0,
        help="only 0 is valid; every parameter is mandatory",
    )
    ap.add_argument(
        "--threshold",
        type=float,
        default=None,
        help="removed override; supplying it is an error",
    )
    ap.add_argument(
        "--temp", default="0.2,0.5", help="writer temperature range 'low,high'"
    )
    ap.add_argument(
        "--parallel", type=int, default=4, help="texts processed at the same time"
    )
    ap.add_argument(
        "--system-file",
        type=Path,
        help="a writer system prompt to test instead of engine.SYSTEM_PROMPT",
    )
    ap.add_argument("--tag", default="")
    return asyncio.run(run(ap.parse_args(argv)))


if __name__ == "__main__":
    raise SystemExit(main())
