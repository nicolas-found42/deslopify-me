#!/usr/bin/env python3
"""Deslopify: take any text and return the same text without AI-slop patterns.

Same meaning, same facts, numbers, names, links and structure. Gone: run-ons and chains of "and", comma splices, em dashes, stock AI
vocabulary, hedges and filler, chatbot phrases, announcing, pep-talk, "not X but Y", generic closing lines.

    zsh -c 'uv run deslop.py draft.txt'                  # the result on stdout, the log on stderr
    zsh -c 'uv run deslop.py draft.txt -o clean.txt'
    pbpaste | zsh -c 'uv run deslop.py -' | pbcopy
    zsh -c 'uv run deslop.py draft.txt --tui'            # live TUI (best in a 150x44+ terminal)

Cheap writer models (DeepSeek V4 Flash, Mistral Nemo) edit; TypeSafe Jev grades every try on the slop battery (`battery_deslop.json`) and
checks that the meaning is kept. Jev is called only through the TypeSafe Python SDK (`typesafe-sdk`, model `jev-1.13`). The key is
OPENROUTER_API_KEY from the environment (exported by ~/.zshenv, so run under zsh) and is never printed.
Every run writes runs/<timestamp>/{report.md,best.txt,input.txt,history.json,events.jsonl}.
"""
from __future__ import annotations

import argparse
import json
import asyncio
import os
import sys
import threading
import time
from datetime import datetime
from pathlib import Path

import battery
import engine
import spec
from state import RunState

HERE = Path(__file__).parent


def parse(argv: list[str] | None = None) -> argparse.Namespace:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("input", nargs="?", default="-", help="text file to deslopify, or - for stdin (default)")
    ap.add_argument('--profile', choices=['general', 'academic'], default='general', help='academic: protect scholarly material and require bidirectional semantic review')
    ap.add_argument('--check-against', type=Path, help='offline preservation check; prints JSON without API calls')
    ap.add_argument("-o", "--output", type=Path, help="write the result here instead of stdout")
    ap.add_argument("--budget", type=float, default=1.0, help="stop once Jev + writer spend reaches this many dollars; 0 = no limit (default 1.00)")
    ap.add_argument("--k", type=int, default=12, help="tries per round for each unit still searching, spread over the writers (default 12)")
    ap.add_argument("--patience", type=int, default=6, help="a unit stops after this many rounds without a new best (default 6)")
    ap.add_argument("--tolerance", type=int, default=1, help="a unit passes with at most this many required parameters failing (default 1; plain human writing fails 1.1 on average)")
    ap.add_argument("--polish", type=int, default=3, help="once every required parameter passes, keep trying for a higher mean until this many rounds pass without a new best; 0 = stop at the first pass (default 3)")
    ap.add_argument("--max-iters", type=int, default=0, help="round limit; 0 = none (default)")
    ap.add_argument("--threshold", type=float, default=None, help="every parameter must reach this; default: each parameter's own threshold from the battery")
    ap.add_argument("--unit-words", type=int, default=220, help="a long text is split into units of about this many words (default 220)")
    ap.add_argument("--temp", default="0.2,0.5", help="writer temperature range for each try, 'low,high' (default 0.2,0.5)")
    ap.add_argument("--allow", default="", help="comma-separated stock words that may stay (for example 'robust,landscape' in a text about statistics or gardening)")
    ap.add_argument("--writers", default=",".join(engine.DEFAULT_WRITERS), help="comma-separated OpenRouter model ids that write the candidates")
    ap.add_argument("--system-file", type=Path, help="a writer system prompt to use instead of engine.SYSTEM_PROMPT (compare prompts with bench.py --system-file)")
    ap.add_argument("--jev-model", default="typesafe/jev-1.14")
    ap.add_argument("--battery", type=Path, default=battery.BATTERY_FILE, help="battery json (default battery_deslop.json)")
    ap.add_argument("--out-dir", type=Path, help="where the run files go (default runs/<timestamp>)")
    ap.add_argument("--tui", action="store_true", help="live TUI instead of a plain log")
    ap.add_argument("--no-hold", action="store_true", help="TUI only: exit when the run ends instead of waiting for a key")
    return ap.parse_args(argv)


def read_input(path: str) -> str:
    return sys.stdin.read() if path == "-" else Path(path).read_text()


def main(argv: list[str] | None = None) -> int:
    args = parse(argv)
    if args.check_against is not None:
        try:
            original = args.check_against.read_text()
            candidate = read_input(args.input)
        except OSError as e:
            print(f'Cannot read check input: {e.strerror or type(e).__name__}', file=sys.stderr)
            return 2
        problems = spec.check(candidate, spec.Source.of(original, args.profile))
        print(json.dumps({'deterministic_checks_passed': not problems, 'problems': problems,
                          'semantic_review_required': candidate != original,
                          'scope': 'Exact protected material, numeric occurrences, detected names, and structure; not proof of factual equivalence.'}, indent=2))
        return 1 if problems else 0
    key = os.environ.get("OPENROUTER_API_KEY")
    if not key:
        print("OPENROUTER_API_KEY is not set. It is exported from ~/.zshenv, so run this under zsh: zsh -c 'uv run deslop.py FILE'", file=sys.stderr)
        return 2
    if args.input == "-" and sys.stdin.isatty():
        print("Give a file, or pipe text in: pbpaste | uv run deslop.py -", file=sys.stderr)
        return 2
    try:
        text = read_input(args.input)
    except OSError as e:
        print(f"Cannot read {args.input}: {e.strerror or e}. Give the path of a text file, or pipe text in with -", file=sys.stderr)
        return 2
    if not text.strip():
        print("The input is empty.", file=sys.stderr)
        return 2
    battery.use(battery.load(args.battery))
    writers = [w.strip() for w in args.writers.split(",") if w.strip()]
    cfg = engine.Config(profile=args.profile, k=args.k, threshold=args.threshold, budget=args.budget or None, max_iters=args.max_iters or None, patience=args.patience, polish=args.polish, tolerance=args.tolerance, writers=writers, temp_range=tuple(float(x) for x in args.temp.split(",")),
                        jev_model=args.jev_model, unit_words=args.unit_words, allow=frozenset(w.strip().lower() for w in args.allow.split(",") if w.strip()),
                        model_concurrency={m: engine.WRITER_SPECS[m].concurrency for m in writers if m in engine.WRITER_SPECS and engine.WRITER_SPECS[m].concurrency})
    out_dir = args.out_dir or HERE / "runs" / datetime.now().strftime("%Y%m%d-%H%M%S")
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "input.txt").write_text(text)
    st = RunState(cfg={"profile": cfg.profile, "writers": cfg.writers, "jev_model": cfg.jev_model, "k": cfg.k, "budget": cfg.budget, "patience": cfg.patience, "threshold": cfg.threshold},
                  out_dir=out_dir, source_text=text)
    system = args.system_file.read_text() if args.system_file else None
    result: dict[str, str] = {}

    def worker() -> None:
        async def go() -> None:
            async with engine.JevScorer(key, cfg.jev_model, request_dir=out_dir / "requests") as scorer:
                result["text"] = await engine.run(cfg, st, scorer, {m: engine.ChatGenerator(key, m, system=system, profile=cfg.profile) for m in cfg.writers}, text)

        try:
            asyncio.run(go())
        except Exception as e:
            if st.status != 'error':
                st.set(status='error', success=False, outcome=f'ERROR: {type(e).__name__}: {str(e)[:200]}')
            print(st.outcome, file=sys.stderr)

    th = threading.Thread(target=worker, daemon=True)
    th.start()
    if args.tui:
        import tui

        tui.watch(st, th, hold=not args.no_hold)
    else:
        shown = 0
        try:
            while th.is_alive():
                snap = st.snapshot()
                for t, msg, _ in list(snap.logq)[shown:]:  # type: ignore[arg-type]
                    print(f"[{t:5.1f}s] {msg}", file=sys.stderr, flush=True)
                shown = len(snap.logq)
                time.sleep(0.3)
        except KeyboardInterrupt:
            st.stop_requested = True
            print("stop requested: finishing this round, then writing the report", file=sys.stderr)
            th.join(timeout=120)
        for t, msg, _ in list(st.snapshot().logq)[shown:]:  # type: ignore[arg-type]
            print(f"[{t:5.1f}s] {msg}", file=sys.stderr)
    th.join(timeout=5)
    if st.status == 'error':
        print(st.outcome or 'Editing failed; no output was written.', file=sys.stderr)
        return 1
    out = result.get("text") or st.text
    if not out:
        print(f"no result: {st.outcome or st.status}", file=sys.stderr)
        return 1
    if args.output:
        args.output.write_text(out)
    else:
        sys.stdout.write(out)
    print(f"{st.outcome}\nreport: {out_dir / 'report.md'}  cost: ${st.cost_jev + st.cost_gen:.4f}", file=sys.stderr)
    return 0 if st.success else 1


if __name__ == "__main__":
    sys.exit(main())
