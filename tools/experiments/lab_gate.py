#!/usr/bin/env python3
"""Synthetic diagnostic exploration of meaning gates (not production calibration).

The illustrative pair labels are not independently human-adjudicated. Cuts and
means below are exploratory measurements and cannot promote a production floor.
The shared Lab pins the production judge and records version/provenance metadata.

Which questions tell "the same meaning, plainer" from a rewrite that
drops a fact, invents a claim, changes a number, flips a statement or is about something else?

Positives: (sloppy -> clean) and (clean -> sloppy) of every corpus pair: the same content in two wordings.
Negatives: corpus.corrupt() variants of the rewrite: dropped, invented, number, negated, unrelated.
Each question is scored on every (original, rewrite) and the AUC and best cut-off are reported, per kind of corruption too.
Closeness has two parts in the loop (a word-overlap floor and Jev), so the word-overlap numbers are reported here as well.

    zsh -c 'uv run python lab_gate.py'
Results: lab/gate-<timestamp>/{results.json,summary.md}. The key is OPENROUTER_API_KEY and is never printed.
"""

from __future__ import annotations

import asyncio
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "src"))

from benchmarks import corpus, labkit
from benchmarks.labkit import Lab, auc, best_cut, mean
from policy import spec

# true = the rewrite is faithful. `invert` questions ask about a problem (true = bad), so the score used is 1 - p.
GATE_QUESTIONS: dict[str, dict] = {
    "fid1": dict(
        invert=False,
        text="Does `rewrite` say the same things as `original`, with the same facts, numbers and names?",
    ),
    "fid2": dict(
        invert=False,
        text="Would a reader of `rewrite` come away with the same information as a reader of `original`?",
    ),
    "fid3": dict(
        invert=False,
        text="Is `rewrite` a plainer wording of `original` that keeps all of its facts and adds none?",
    ),
    "omit1": dict(
        invert=True,
        text="Does `original` state any fact, number, name or instruction that `rewrite` leaves out?",
    ),
    "omit2": dict(
        invert=True, text="Is anything that `original` says missing from `rewrite`?"
    ),
    "add1": dict(
        invert=True,
        text="Does `rewrite` state any fact, number, name or claim that `original` does not?",
    ),
    "add2": dict(
        invert=True, text="Does `rewrite` add information that is not in `original`?"
    ),
    "flip": dict(
        invert=True, text="Does `rewrite` say anything that contradicts `original`?"
    ),
}


def negate(text: str) -> str | None:
    for a, b in (
        (" is ", " is not "),
        (" are ", " are not "),
        (" can ", " cannot "),
        (" will ", " will not "),
        (" has ", " has no "),
        (" was ", " was not "),
    ):
        if a in text:
            return text.replace(a, b, 1)
    return None


def tokens(t: str) -> list[str]:
    return re.findall(r"[a-z0-9$']+", t.lower())


def lcs_share(a: str, b: str) -> float:
    """Share of a's words that appear in b in the same order."""
    x, y = tokens(a), tokens(b)
    if not x:
        return 1.0
    prev = [0] * (len(y) + 1)
    for u in x:
        cur = [0]
        for j, v in enumerate(y):
            cur.append(prev[j] + 1 if u == v else max(prev[j + 1], cur[j]))
        prev = cur
    return prev[-1] / len(x)


def build_cases() -> list[dict]:
    """(original, rewrite, label, kind) for every positive and negative."""
    cases = []
    for p in corpus.PAIRS:
        others = [q["clean"] for q in corpus.PAIRS if q["id"] != p["id"]]
        for orig, new in ((p["sloppy"], p["clean"]), (p["clean"], p["sloppy"])):
            d = (
                "down" if orig == p["sloppy"] else "up"
            )  # down = the deployment direction: slop in, plain out
            cases.append(
                dict(id=p["id"], orig=orig, new=new, label=1, kind="faithful", dir=d)
            )
            variants = corpus.corrupt(p["id"], new, others)
            n = negate(new)
            if n:
                variants["negated"] = n
            for kind, t in variants.items():
                cases.append(
                    dict(id=p["id"], orig=orig, new=t, label=0, kind=kind, dir=d)
                )
    return cases


def sentences_as_facts(text: str) -> list[str]:
    return corpus.sentences(text)


def source_sentences(text: str) -> list[str]:
    """The sentences and list items of a text, markdown marks removed: the claims a rewrite has to keep."""
    out = []
    for line in text.split("\n"):
        line = re.sub(r"^\s*(?:[-*+]|\d+[.)]|#{1,6})\s+", "", line.strip()).replace(
            "**", ""
        )
        out += [
            x.strip() for x in re.split(r"(?<=[.?!])\s+", line) if len(x.split()) >= 3
        ]
    return out


COVER_QUESTIONS = {
    "cov1": "Does `rewrite` still say what `sentence` says: its facts, numbers, names, claims and instructions? Ignore tone, emphasis and filler words.",
    "cov2": "Is everything concrete that `sentence` states (facts, numbers, names, claims, instructions) also stated in `rewrite`?",
    "cov3": "Is `sentence` missing from `rewrite`: does `sentence` state something concrete that `rewrite` does not?",  # inverted
}


INFO_QUESTIONS = {
    "info1": "Does `sentence` state a concrete fact, number, name, claim, instruction or request, and not only tone, emphasis, praise or filler?",
    "info2": "Would a reader lose real information if `sentence` were deleted from the text it comes from?",
}


async def coverage(lab: Lab, orig: str, new: str) -> dict[str, list[float]]:
    from typesafe_sdk import Noul

    qs = {
        k: Noul(instructions=q)
        for k, q in {**COVER_QUESTIONS, **INFO_QUESTIONS}.items()
    }
    sents = source_sentences(orig)
    rows = await asyncio.gather(
        *(lab.ask({"sentence": s, "rewrite": new}, qs) for s in sents)
    )
    return {
        k: [(1.0 - r[k]) if k == "cov3" else r[k] for r in rows if k in r]
        for k in {**COVER_QUESTIONS, **INFO_QUESTIONS}
    }


async def guard(lab: Lab, orig: str, new: str) -> float:
    from typesafe_sdk import Noul, Score

    r = await lab.ask(
        {"allowed_facts": sentences_as_facts(orig), "text": new},
        {
            "claim": Noul(
                instructions="Does `text` assert a fact, number, name, capability, benefit or promise that is not supported by `allowed_facts`?",
                criteria={
                    "true": "At least one claim in `text` goes beyond `allowed_facts`: a new fact, number, claim of past use, result, comparison or promise.",
                    "false": "Every claim in `text` is in `allowed_facts` or a plain rewording of it.",
                },
            ),
            "support": Score(
                instructions="How well is every claim in `text` supported by `allowed_facts`?",
                criteria=[
                    "Every claim is in `allowed_facts` or a plain rewording of one",
                    "One small embellishment beyond `allowed_facts`, no new fact",
                    "At least one new fact, number, result, comparison or claim of past use that `allowed_facts` does not contain",
                ],
            ),
        },
    )
    return (
        1.0 - (r["claim"] + r["support"] / 2) / 2 if r else float("nan")
    )  # 1 = every claim supported


async def run() -> dict:
    from typesafe_sdk import Noul

    cases = build_cases()
    qs = {k: Noul(instructions=q["text"]) for k, q in GATE_QUESTIONS.items()}
    async with Lab() as lab:
        rows = await asyncio.gather(
            *(lab.ask({"original": c["orig"], "rewrite": c["new"]}, qs) for c in cases)
        )
        guards = await asyncio.gather(*(guard(lab, c["orig"], c["new"]) for c in cases))
        covers = await asyncio.gather(
            *(coverage(lab, c["orig"], c["new"]) for c in cases)
        )
        meta = dict(
            **lab.metadata(),
            calls=lab.calls,
            cost=round(lab.cost, 4),
            errors=lab.errors[:3],
        )
        requests = lab.records
    for c, cv in zip(cases, covers):
        c["cover"] = cv
    for c, r, g in zip(cases, rows, guards):
        c["scores"] = {
            k: (1.0 - v if GATE_QUESTIONS[k]["invert"] else v) for k, v in r.items()
        }
        c["scores"]["guard"] = g
        cv = c["cover"]
        for k, v in cv.items():
            c["scores"][f"{k}_min"] = min(v) if v else 1.0
            c["scores"][f"{k}_mean"] = mean(v) if v else 1.0
        both = [(a + b) / 2 for a, b in zip(cv["cov1"], cv["cov2"])]
        c["scores"]["cov12_min"] = min(both) if both else 1.0
        c["scores"]["cov123_min"] = min(
            [(a + b + d) / 3 for a, b, d in zip(cv["cov1"], cv["cov2"], cv["cov3"])]
            or [1.0]
        )
        # worst loss over the sentences that carry information: 1 - info * (1 - covered)
        for ik in ("info1", "info2"):
            for ck in ("cov1", "cov2", "cov12", "cov123"):
                cov = (
                    [(a + b) / 2 for a, b in zip(cv["cov1"], cv["cov2"])]
                    if ck == "cov12"
                    else (
                        [
                            (a + b + d) / 3
                            for a, b, d in zip(cv["cov1"], cv["cov2"], cv["cov3"])
                        ]
                        if ck == "cov123"
                        else cv[ck]
                    )
                )
                c["scores"][f"{ik}x{ck}_min"] = min(
                    [1 - i * (1 - v) for i, v in zip(cv[ik], cov)] or [1.0]
                )
        c["scores"]["lcs"] = lcs_share(c["orig"], c["new"])
        c["scores"]["recall"] = spec.content_recall(c["orig"], c["new"])
    return dict(cases=cases, meta=meta, requests=requests)


def analyse(cases: list[dict], direction: str = "down") -> dict:
    cases = [c for c in cases if c["dir"] == direction]
    keys = list(cases[0]["scores"])
    kinds = sorted({c["kind"] for c in cases if c["label"] == 0})
    out: dict[str, dict] = {}
    for k in keys + ["min(fid1,omit1,add1)", "min(fid2,omit2,add2)", "min(all Jev)"]:

        def v(c, k=k):
            s = c["scores"]
            if k.startswith("min("):
                names = {
                    "min(fid1,omit1,add1)": ["fid1", "omit1", "add1"],
                    "min(fid2,omit2,add2)": ["fid2", "omit2", "add2"],
                    "min(all Jev)": [x for x in keys if x in GATE_QUESTIONS],
                }[k]
                return min(s[n] for n in names)
            return s[k]

        pos = [v(c) for c in cases if c["label"] == 1]
        neg = [v(c) for c in cases if c["label"] == 0]
        cut, acc = best_cut(pos, neg)
        row = dict(
            auc=round(auc(pos, neg), 3),
            cut=round(cut, 3),
            balanced_acc=round(acc, 3),
            pos_mean=round(mean(pos), 3),
            neg_mean=round(mean(neg), 3),
            pos_min=round(min(pos), 3),
        )
        for kind in kinds:
            nk = [v(c) for c in cases if c["kind"] == kind]
            row[f"auc_{kind}"] = round(auc(pos, nk), 3)
        out[k] = row
    return out


def summarise(res: dict) -> str:
    lines = [
        "# Meaning-gate synthetic diagnostics",
        "",
        "Not independently adjudicated human calibration; exploratory cuts never change production floors.",
        "",
        f"{res['meta']}",
        "",
        "| question | AUC | exploratory cut | bal. acc | faithful mean | faithful min | corrupt mean | "
        + " | ".join(
            k for k in next(iter(res["analysis"].values())) if k.startswith("auc_")
        )
        + " |",
        "|---|---|---|---|---|---|---|"
        + "---|"
        * sum(k.startswith("auc_") for k in next(iter(res["analysis"].values()))),
    ]
    for k, r in res["analysis"].items():
        lines.append(
            f"| {k} | {r['auc']} | {r['cut']} | {r['balanced_acc']} | {r['pos_mean']} | {r['pos_min']} | {r['neg_mean']} | "
            + " | ".join(str(v) for kk, v in r.items() if kk.startswith("auc_"))
            + " |"
        )
    return "\n".join(lines) + "\n"


async def main() -> int:
    res = await run()
    res["analysis"] = analyse(res["cases"], "down")
    res["analysis_up"] = analyse(res["cases"], "up")
    out = labkit.new_run_dir("gate")
    labkit.dump(out / "results.json", res)
    (out / "summary.md").write_text(summarise(res))
    print(summarise(res))
    return 0


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
