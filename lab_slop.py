#!/usr/bin/env python3
"""Jev screening of the slop parameters (TypeSafe SDK only, no writer model): which phrasing of each parameter separates plain
text from sloppy text best?

For every candidate phrasing:
  auc_all     plain texts (clean pairs + PLAIN) vs the hand-written sloppy texts
  auc_inject  the same plain texts vs themselves with ONE pattern added by code (the targeted negative), when the parameter has an injector
  fp          mean score on plain texts (a parameter that scores plain text low would make the loop chase nothing)
  noise       sd of 3 scorings of one text in shuffled order is measured separately (E-noise)

    zsh -c 'uv run python lab_slop.py screen'
Results: lab/slop-<timestamp>/results.json and summary.md. The key is OPENROUTER_API_KEY and is never printed.
"""
from __future__ import annotations

import asyncio
import json
import sys
from pathlib import Path

import corpus
import labkit
from labkit import INJECTORS, Lab, auc, mean, paired_win
from slop_candidates import CANDIDATES

HERE = Path(__file__).parent
PREFIXES = {"none": "", "writing": "`text` is a piece of writing. "}


def question(spec: dict, i: int, prefix: str = ""):
    from typesafe_sdk import Noul, Score

    if spec["kind"] == "score":
        return Score(instructions=prefix + spec["phrasings"][i], criteria=list(spec["levels"]))
    return Noul(instructions=prefix + spec["phrasings"][i])


def norm(spec: dict, v: float) -> float:
    return v / max(1, len(spec["levels"]) - 1) if spec["kind"] == "score" else v


async def score_all(lab: Lab, text: str, qs: dict, prefix_name: str = "none") -> dict[str, float]:
    return await lab.ask_many({"text": text}, qs)


def all_questions(prefix: str = "") -> dict:
    return {f"{pid}#{i}": question(spec, i, prefix) for pid, spec in CANDIDATES.items() for i in range(len(spec["phrasings"]))}


async def screen(lab: Lab, out) -> dict:
    clean = [(p["id"], p["clean"]) for p in corpus.PAIRS] + [(p["id"], p["clean"]) for p in corpus.PLAIN]
    sloppy = [(p["id"], p["sloppy"]) for p in corpus.PAIRS]
    texts: dict[str, str] = {f"clean:{i}": t for i, t in clean}
    texts.update({f"sloppy:{i}": t for i, t in sloppy})
    for name, fn in INJECTORS.items():
        for i, t in clean:
            texts[f"inj-{name}:{i}"] = fn(t)
    qs = all_questions()
    keys = list(texts)
    rows = await asyncio.gather(*(score_all(lab, texts[k], qs) for k in keys))
    S = dict(zip(keys, rows))  # text key -> question key -> raw
    result: dict[str, dict] = {}
    for pid, spec in CANDIDATES.items():
        for i in range(len(spec["phrasings"])):
            qk = f"{pid}#{i}"
            val = lambda tk: norm(spec, S[tk][qk]) if qk in S[tk] else float("nan")  # noqa: E731
            pos = [val(f"clean:{i2}") for i2, _ in clean]
            neg = [val(f"sloppy:{i2}") for i2, _ in sloppy]
            row = {"phrasing": spec["phrasings"][i], "auc_all": round(auc(pos, neg), 3), "fp": round(mean(pos), 3), "sloppy_mean": round(mean(neg), 3)}
            if spec["inject"]:
                inj = [val(f"inj-{spec['inject']}:{i2}") for i2, _ in clean]
                row["auc_inject"] = round(auc(pos, inj), 3)
                row["paired_inject"] = round(paired_win(pos, inj), 3)
                row["inject_mean"] = round(mean(inj), 3)
            result[qk] = row
    # cross-talk: how much does each injector move each parameter's best phrasing? (specificity)
    labkit.dump(out / "scores.json", S)
    return result


def summarise(res: dict) -> str:
    lines = ["# Slop parameter screening (Jev only)", "", f"{len(res)} phrasings. auc_all = plain vs hand-written sloppy; auc_inject = plain vs plain + ONE injected pattern; "
             "fp = mean score on plain text (should be high).", "", "| phrasing | auc_all | auc_inject | paired | fp | sloppy mean | text |", "|---|---|---|---|---|---|---|"]
    for qk, r in res.items():
        lines.append(f"| {qk} | {r['auc_all']} | {r.get('auc_inject', '')} | {r.get('paired_inject', '')} | {r['fp']} | {r['sloppy_mean']} | {r['phrasing'][:90]} |")
    return "\n".join(lines) + "\n"


def latest(name: str) -> Path:
    return sorted((HERE / "lab").glob(f"slop-2*/{name}"))[-1]


def pct(xs: list[float], q: float) -> float:
    xs = sorted(xs)
    return xs[min(len(xs) - 1, max(0, round(q * (len(xs) - 1))))]


def select(S: dict) -> dict:
    """Per parameter: the phrasing with the best separation, its pass threshold, and the evidence. Rule (documented in the README):
    separation = AUC of plain text vs the text with the pattern added by code (vs the hand-written sloppy texts when no injector exists);
    ties within 0.01 go to the higher mean on plain text. The threshold is the 10th percentile of the plain-text scores (so about 90% of plain texts pass),
    rounded down to 0.05 and clamped to [0.5, 0.8]."""
    clean = [k for k in S if k.startswith("clean:")]
    chosen: dict[str, dict] = {}
    for pid, spec in CANDIDATES.items():
        rows: list[dict] = []
        for i in range(len(spec["phrasings"])):
            qk = f"{pid}#{i}"
            val = lambda tk: norm(spec, S[tk][qk])  # noqa: E731
            pos = [val(k) for k in clean]
            negk = [f"inj-{spec['inject']}:{k.split(':', 1)[1]}" for k in clean] if spec["inject"] else [k for k in S if k.startswith("sloppy:")]
            neg = [val(k) for k in negk]
            a = auc(pos, neg)
            t = min(0.8, max(0.5, int(pct(pos, 0.1) * 20) / 20))
            row = dict(id=pid, qk=qk, phrasing=spec["phrasings"][i], auc=round(a, 3), plain_mean=round(mean(pos), 3), neg_mean=round(mean(neg), 3),
                       threshold=round(t, 2), plain_pass=round(sum(p >= t for p in pos) / len(pos), 3), neg_fail=round(sum(n < t for n in neg) / len(neg), 3))
            rows.append(row)
        top = max(r["auc"] for r in rows)
        best = max((r for r in rows if r["auc"] >= top - 0.01), key=lambda r: r["plain_mean"])
        chosen[pid] = best
    return chosen


def corpus_texts() -> dict[str, str]:
    texts: dict[str, str] = {}
    clean = [(p["id"], p["clean"]) for p in corpus.PAIRS] + [(p["id"], p["clean"]) for p in corpus.PLAIN]
    for i, t in clean:
        texts[f"clean:{i}"] = t
    for p in corpus.PAIRS:
        texts[f"sloppy:{p['id']}"] = p["sloppy"]
    for name, fn in INJECTORS.items():
        for i, t in clean:
            texts[f"inj-{name}:{i}"] = fn(t)
    return texts


async def prefix_test(lab: Lab, chosen: dict, out) -> dict:
    """Does a short instruction prefix change how well the chosen phrasings separate? (Jev is sensitive to the prefix: lab E9.)"""
    texts = corpus_texts()
    clean = [k for k in texts if k.startswith("clean:")]
    res: dict[str, dict] = {}
    for pname, prefix in PREFIXES.items():
        qs = {pid: question(CANDIDATES[pid], int(c["qk"].split("#")[1]), prefix) for pid, c in chosen.items()}
        rows = dict(zip(texts, await asyncio.gather(*(lab.ask_many({"text": t}, qs) for t in texts.values()))))
        for pid in chosen:
            spec = CANDIDATES[pid]
            val = lambda k: norm(spec, rows[k][pid])  # noqa: E731
            negk = [f"inj-{spec['inject']}:{k.split(':', 1)[1]}" for k in clean] if spec["inject"] else [k for k in texts if k.startswith("sloppy:")]
            pos, neg = [val(k) for k in clean], [val(k) for k in negk]
            res.setdefault(pid, {})[pname] = dict(auc=round(auc(pos, neg), 3), plain=round(mean(pos), 3), neg=round(mean(neg), 3))
    return res


async def noise_test(lab: Lab, chosen: dict, n_texts: int = 8, reps: int = 4) -> dict:
    """The same text scored `reps` times with the questions in shuffled order: per-parameter sd (the noise a threshold has to clear)."""
    import random

    texts = list(corpus_texts().values())
    pick = random.Random(2).sample(texts, n_texts)
    qs = {pid: question(CANDIDATES[pid], int(c["qk"].split("#")[1])) for pid, c in chosen.items()}
    sds: dict[str, list[float]] = {pid: [] for pid in chosen}
    for t in pick:
        runs = []
        for r in range(reps):
            order = list(qs)
            random.Random(100 + r).shuffle(order)
            runs.append(await lab.ask_many({"text": t}, {k: qs[k] for k in order}))
        for pid in chosen:
            sds[pid].append(labkit.sd([norm(CANDIDATES[pid], run[pid]) for run in runs if pid in run]))
    return {pid: round(mean(v), 4) for pid, v in sds.items()}


async def main(which: list[str]) -> int:
    mode = which[0] if which else "screen"
    out = labkit.new_run_dir(f"slop-{mode}" if mode != "screen" else "slop")
    async with Lab() as lab:
        if mode == "screen":
            res = await screen(lab, out)
            labkit.dump(out / "chosen.json", select(json.loads((out / "scores.json").read_text())))
            (out / "summary.md").write_text(summarise(res))
        else:
            chosen = json.loads(latest("chosen.json").read_text())
            res = await (prefix_test(lab, chosen, out) if mode == "prefix" else noise_test(lab, chosen))
        labkit.dump(out / "results.json", res)
        print(json.dumps(res, indent=1) if mode != "screen" else summarise(res))
        print(f"calls {lab.calls}, cost ${lab.cost:.4f}, errors {lab.errors[:3]}")
    return 0


if __name__ == "__main__":
    sys.exit(asyncio.run(main(sys.argv[1:])))
