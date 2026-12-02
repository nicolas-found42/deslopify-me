> **Historical.** This page describes an earlier, pre-mandatory version of the scorer (28 parameters, rubric 2.0 or older). The current 56-parameter rubric is documented in [README.md](README.md).

# Source: how the battery was built

The files that screen candidate phrasings, derive thresholds and generate `battery_deslop.json`, plus the experiment behind `faithful`. Line-for-line copies, taken at commit `4eadaaf`. Read-only: edit the originals in the repository root. See [code-index.md](code-index.md) for where each rule lives.

---

## `make_battery.py`

Builds `battery_deslop.json` from the screening results and decides required, advisory or dropped. Original file: `make_battery.py`, 87 lines.

`````python
#!/usr/bin/env python3
"""Build battery_deslop.json from the Jev screening (lab_slop.py) and the computed rules (spec.py).

    uv run python make_battery.py [lab/slop-<timestamp>/chosen.json]
Which parameters are kept, and whether they block the stop rule, is decided here from the measured evidence:
  required  the chosen phrasing separates plain text from the same text with the pattern added (AUC >= 0.95) AND plain text scores
            0.75 or more on average (so a plain text can pass it)
  advisory  it separates (AUC >= 0.85) but plain text scores low on it, so it would never pass: shown, and part of the mean, not blocking
  dropped   it does not separate (AUC < 0.85)
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

import battery
from battery import Param
from slop_candidates import CANDIDATES

HERE = Path(__file__).parent

COMPUTED_PARAMS = [
    Param("len_sentence", "structure", "no sentence over 25 words", "No sentence in the text is longer than 25 words.", "marketingskills copy-editing; slatedb simple-english; circleci SentenceLength", kind="computed"),
    Param("conj", "structure", "max 3 conjunctions per sentence", "No sentence in the text has more than three conjunctions (and, but, or, so, because, while).", "marketingskills copy-editing", kind="computed"),
    Param("and_chain", "structure", "no chains of 'and'", "The word 'and' appears no more than about four times per 100 words.", "run-ons: stop-slop; anti-ai-slop", kind="computed"),
    Param("commas", "structure", "max 3 commas per sentence", "No sentence in the text has more than three commas.", "circleci-docs Max3Commas", kind="computed"),
    Param("staccato", "structure", "no staccato run", "The text never has four or more short sentences (8 words or fewer) in a row.", "anti-ai-slop parataxis", kind="computed"),
    Param("splice", "structure", "no comma splice", "No two complete sentences in the text are joined by only a comma.", "comma splices are run-ons; Jev cannot see them (lab E6, AUC 0.59-0.77)", kind="computed"),
    Param("dash", "lexical", "no em dash", "The text has no em dashes, en dashes or spaced hyphens used as dashes.", "stop-slop #6; humanizer #14", kind="computed"),
    Param("bang", "lexical", "no ! or emoji", "The text has no exclamation marks and no emoji.", "anti-ai-slop; humanizer #18", kind="computed"),
    Param("lex_stock", "lexical", "no stock AI words", "The text uses none of the stock AI words such as seamless, leverage, unlock, robust, delve or pivotal.", "anti-ai-slop banned-words; humanizer #7", kind="computed"),
    Param("lex_phrase", "lexical", "no chatbot or announcing phrases", "The text has no chatbot, filler or announcing phrases such as 'let me know', 'it's worth noting' or 'in this article we'.", "humanizer #20 #28; stop-slop", kind="computed"),
    Param("negpar_rx", "lexical", "no 'not X but Y'", "The text has no 'not just X, but Y' or 'it's not X, it's Y' construction.", "stop-slop; humanizer #9", kind="computed"),
]


# Overrides from the evidence the screening summary does not capture
DROP = {
    "rhythm": "its sentence-length question scores the hand-written sloppy texts ABOVE the plain ones (AUC 0.15 on them): the wrong direction",
    "oneidea": "plain text scores 0.47 on it, so it could not guide an edit; the computed length, comma and conjunction rules cover run-ons",
}


GATE_PARAMS = [
    Param("faithful", "meaning", "keeps all the content", "The text keeps every fact, number, name and claim of the original, in plainer words, and adds none.",
          "lab_gate.py: fid3 had AUC 0.97; a dropped sentence is best cut at 0.73, every other corruption below 0.48", kind="gate", threshold=0.7),
]


def build(chosen: dict) -> tuple[list[Param], dict]:
    jev, notes = [], {}
    for pid, c in chosen.items():
        spec = CANDIDATES[pid]
        auc, plain = c["auc"], c["plain_mean"]
        if pid in DROP:
            notes[pid] = "dropped: " + DROP[pid]
            continue
        if auc < 0.85:
            notes[pid] = f"dropped (AUC {auc})"
            continue
        required = auc >= 0.95 and plain >= 0.75
        i = int(c["qk"].split("#")[1])
        notes[pid] = f"{'required' if required else 'advisory'} (AUC {auc}, plain mean {plain}, threshold {c['threshold']})"
        ev = f"{spec['source']}; lab_slop: phrasing {c['qk']}, AUC {auc}, plain mean {plain}, threshold {c['threshold']} (10th percentile of plain texts)"
        if spec["kind"] == "score":
            jev.append(Param(pid, "style", spec["label"], spec["phrasings"][i].replace("How plain are the words in `text`?", "The text uses plain words instead of formal ones."),
                             ev, required, "score", tuple(spec["levels"]), spec["phrasings"][i], c["threshold"]))
        else:
            jev.append(Param(pid, "style", spec["label"], spec["phrasings"][i], ev, required, "jev", threshold=c["threshold"]))
    jev.sort(key=lambda p: (not p.required, p.id))
    return COMPUTED_PARAMS + GATE_PARAMS + jev, notes


def main() -> int:
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else sorted((HERE / "lab").glob("slop-2*/chosen.json"))[-1]
    params, notes = build(json.loads(path.read_text()))
    battery.dump(HERE / "battery_deslop.json", params, {"from": str(path.relative_to(HERE)), "decisions": notes})
    n_req = sum(p.required for p in params)
    print(f"{len(params)} parameters ({n_req} required) from {path.relative_to(HERE)}")
    for k, v in notes.items():
        print(f"  {k}: {v}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
`````

---

## `slop_candidates.py`

Candidate phrasings for each judged parameter, and which injector adds each pattern. Original file: `slop_candidates.py`, 89 lines.

`````python
"""Candidate slop parameters with several phrasings each, screened by lab_slop.py against the corpus (Jev only).

Every statement is true of a text that is free of the pattern, so a high score is good. `inject` names the labkit injector that
adds exactly this pattern to a plain text (the targeted negative). Score parameters list ordered `levels`, worst first.
Sources are the GitHub rule sets the patterns come from."""
from __future__ import annotations

# id -> dict(label, kind, inject, source, phrasings (Noul statements or Score questions), levels (Score only))
CANDIDATES: dict[str, dict] = {
    "filler": dict(label="no filler adverbs", kind="jev", inject="filler", source="stop-slop #1; humanizer filler",
                   phrasings=["The text uses no filler adverbs that only add emphasis, such as really, very, truly, incredibly or absolutely.",
                              "Every adverb in the text changes the meaning of the word it modifies, with no empty intensifiers.",
                              "The text states things plainly, without intensifiers or emphasis words."]),
    "hedge": dict(label="no hedge words", kind="jev", inject="hedge", source="humanize hedge density; humanizer #24",
                  phrasings=["The text has no hedge words such as might, perhaps, potentially, arguably or somewhat.",
                             "The text commits to its claims instead of softening them with qualifiers.",
                             "The text states its claims directly, and uses a qualifier only where the uncertainty is real."]),
    "stock": dict(label="no stock AI vocabulary", kind="jev", inject="stock", source="anti-ai-slop banned-words; humanizer #7",
                  phrasings=["The text uses none of the stock AI vocabulary such as seamless, leverage, unlock, streamline, robust, delve, tapestry or landscape.",
                             "The text uses ordinary words where an AI writer would use words like leverage, robust, delve or foster.",
                             "The words in the text are the ones a person would pick, not the ones typical of AI-generated text."]),
    "chatbot": dict(label="no chatbot phrases", kind="jev", inject="chatbot", source="humanizer #20; humanize RLHF fingerprint",
                    phrasings=["The text has no chatbot phrases such as 'I hope this helps', 'let me know', 'happy to help' or 'great question'.",
                               "The text has no assistant-style pleasantries, offers of further help or praise of the question.",
                               "The text does not sound like a chatbot reply."]),
    "meta": dict(label="no meta-commentary", kind="jev", inject="meta", source="stop-slop; humanizer #28",
                 phrasings=["The text has no meta-commentary about itself, such as 'it's worth noting', 'here's the thing' or 'in this article we'll'.",
                            "The text says what it means without announcing what it is about to say.",
                            "The text goes straight to the content, with no signposting or announcement."]),
    "throat": dict(label="no throat-clearing", kind="jev", inject="throat", source="stop-slop; humanizer #28",
                   phrasings=["The text gets to the point with no throat-clearing opener or announcement.",
                              "The first sentence of the text already carries content, not a warm-up.",
                              "The text opens with substance rather than a framing statement or an announcement."]),
    "pep": dict(label="no pep-talk tone", kind="jev", inject="pep", source="anti-ai-slop",
                phrasings=["The text has no corporate pep-talk or cheerleading tone.",
                           "The text has no motivational slogans or enthusiastic exhortations.",
                           "The tone of the text is calm and matter-of-fact, not excited."]),
    "puffery": dict(label="no puffery", kind="jev", inject="puffery", source="humanizer #1 #4 (significance inflation, promotional tone)",
                    phrasings=["The text has no promotional language or inflated claims of significance.",
                               "The text uses no superlatives such as ultimate, game-changing or world-class, and calls nothing a testament, a milestone or pivotal.",
                               "The claims in the text are modest and factual."]),
    "vague": dict(label="no vague declaratives", kind="jev", inject="generic", source="stop-slop #4; humanizer #25 generic conclusions",
                  phrasings=["The text has no vague declarative that fails to name a specific thing.",
                             "Every sentence of the text says something specific rather than a general statement that could fit any topic.",
                             "The text names concrete things and avoids generic statements about importance, impact or the future."]),
    "padding": dict(label="no padding", kind="jev", inject="padding", source="humanizer #23 filler",
                    phrasings=["Every sentence in the text adds information.",
                               "The text has no filler sentences that restate an earlier point.",
                               "Nothing in the text could be removed without losing information."]),
    "negpar": dict(label="no 'not X but Y'", kind="jev", inject="negpar", source="stop-slop; humanizer #9",
                   phrasings=["The text has no 'not X, but Y' or 'it's not just X, it's Y' construction.",
                              "The text makes its points directly instead of denying one claim and then asserting another.",
                              "The text contains no negation-then-assertion contrast."]),
    "active": dict(label="active voice", kind="jev", inject=None, source="stop-slop #3; anti-ai-slop",
                   phrasings=["Every sentence in the text has a clear subject doing something in active voice.",
                              "The text uses the active voice, with people or named things as the subjects.",
                              "The text avoids passive constructions and things acting like people."]),
    "voice": dict(label="a person's voice", kind="jev", inject=None, source="humanizer personality",
                  phrasings=["The text reads as one particular person talking, with a point of view.",
                             "The text sounds written by a person, not generated by AI.",
                             "The text has a human voice rather than a generic corporate one."]),
    "plain": dict(label="plain words", kind="score", inject="formal", source="humanize specificity",
                  phrasings=["How plain are the words in `text`?",
                             "How close are the words in `text` to the everyday words a person would use?",
                             "How formal or business-like are the words in `text`? Plain words score high."],
                  levels=["Mostly formal or business words (utilize, facilitate, regarding)", "A mix of plain and formal words",
                          "Plain everyday words throughout"]),
    "rhythm": dict(label="varied sentence length", kind="score", inject="runon", source="anti-ai-slop; humanize burstiness",
                   phrasings=["How varied is the sentence length in `text`?",
                              "Do the sentences in `text` differ in length, or are they all about the same?"],
                   levels=["Sentences are all about the same length", "Some variation", "A clear mix of short and longer sentences"]),
    "oneidea": dict(label="one idea per sentence", kind="score", inject="runon", source="marketingskills copy-editing",
                    phrasings=["How many ideas does each sentence of `text` carry?",
                               "Does each sentence of `text` carry a single idea or fact?"],
                    levels=["Several sentences pack two or more separate ideas or facts", "One sentence packs two or more separate ideas",
                            "Every sentence carries one idea or fact"]),
    "participle": dict(label="no tacked-on -ing clause", kind="jev", inject="participle", source="humanizer #3 (superficial -ing analyses); marketingskills trailing pile-on",
                       phrasings=["No sentence in the text ends with a tacked-on phrase that adds shallow commentary, such as ', highlighting its importance' or ', ensuring a seamless experience'.",
                                  "Each sentence of the text ends where its own point ends, with no trailing participle phrase that comments on it.",
                                  "The text has no sentences that end in a clause starting with -ing that only restates the point's significance."]),
    "attrib": dict(label="no vague attribution", kind="jev", inject="attrib", source="humanizer #5 (vague attributions)",
                   phrasings=["The text attributes no claim to unnamed sources such as 'experts say', 'studies show' or 'many believe'.",
                              "Every claim in the text is either stated as fact or tied to a named source.",
                              "The text has no appeal to unspecified authorities or to what people widely believe."]),
    "closer": dict(label="no generic upbeat closer", kind="jev", inject="generic", source="humanizer #25 (generic positive conclusions); slop-guard closing_aphorism",
                   phrasings=["The text does not end with a generic upbeat conclusion about the future or the bigger picture.",
                              "The last sentence of the text adds information instead of summing up in a vague, hopeful way.",
                              "The text ends on a concrete point, not on a quotable closing line."]),
}
`````

---

## `lab_slop.py`

The screening that picks each parameter's phrasing and threshold. Original file: `lab_slop.py`, 191 lines.

`````python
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
`````

---

## `labkit.py`

The lab harness: injectors that add a slop pattern to plain text, AUC and helpers. Original file: `labkit.py`, 192 lines.

`````python
"""Helpers for the Jev experiments (lab_*.py): statistics, a retrying SDK client, and slop injectors that make a plain text
sloppy in one known way. Jev only through the TypeSafe Python SDK; the key is OPENROUTER_API_KEY and is never printed."""
from __future__ import annotations

import asyncio
import json
import os
import random
import re
import statistics
from datetime import datetime
from pathlib import Path

HERE = Path(__file__).parent
SYSTEMONE_BASE = "https://openrouter.ai/api"


# --------------------------------------------------------------------------- statistics
def sd(xs: list[float]) -> float:
    return statistics.pstdev(xs) if len(xs) > 1 else 0.0


def mean(xs) -> float:
    xs = list(xs)
    return sum(xs) / len(xs) if xs else float("nan")


def auc(pos: list[float], neg: list[float]) -> float:
    """Probability that a random positive scores above a random negative (ties count half)."""
    if not pos or not neg:
        return float("nan")
    return sum((p > n) + 0.5 * (p == n) for p in pos for n in neg) / (len(pos) * len(neg))


def paired_win(pos: list[float], neg: list[float]) -> float:
    """Share of index-aligned pairs where the positive scores above the negative (ties count half)."""
    pairs = list(zip(pos, neg))
    return sum((p > n) + 0.5 * (p == n) for p, n in pairs) / len(pairs) if pairs else float("nan")


def best_cut(pos: list[float], neg: list[float]) -> tuple[float, float]:
    """(threshold, balanced accuracy): the cut-off that best splits positives (>=) from negatives (<)."""
    best = (0.5, 0.0)
    for t in sorted(set(pos + neg)):
        acc = (sum(p >= t for p in pos) / len(pos) + sum(n < t for n in neg) / len(neg)) / 2
        if acc > best[1]:
            best = (t, acc)
    return best


# --------------------------------------------------------------------------- Jev access
class Lab:
    def __init__(self, concurrency: int = 12, model: str = "jev-1.13"):
        from typesafe_sdk import AsyncTypeSafeClient

        self.client = AsyncTypeSafeClient(api_key=os.environ["OPENROUTER_API_KEY"], base_url=SYSTEMONE_BASE, model=model)
        self.sem = asyncio.Semaphore(concurrency)
        self.cost = 0.0
        self.calls = 0
        self.errors: list[str] = []
        self.rng = random.Random(3)

    async def __aenter__(self):
        await self.client.__aenter__()
        return self

    async def __aexit__(self, *a):
        await self.client.__aexit__(*a)

    async def ask(self, state, questions: dict) -> dict[str, float]:
        """One system_one request: key -> noul probability, or the raw score for Score questions (the caller normalises)."""
        for i in range(5):
            try:
                async with self.sem:
                    r = await self.client.system_one(state, questions)
                try:
                    self.cost += float(r.raw_http_response.json()["usage"]["cost"])
                except Exception:
                    pass
                self.calls += 1
                out = {k: float(v.noul) for k, v in r.nouls.items()}
                out.update({k: float(v.score) for k, v in r.scores.items()})
                return out
            except Exception as e:  # rate limits, timeouts
                if i == 4:
                    self.errors.append(f"{type(e).__name__}: {str(e)[:100]}")
                    return {}
                await asyncio.sleep(1.5 * (i + 1) + self.rng.random())
        return {}

    async def ask_many(self, state, questions: dict, chunk: int = 40) -> dict[str, float]:
        keys = list(questions)
        parts = await asyncio.gather(*(self.ask(state, {k: questions[k] for k in keys[i : i + chunk]}) for i in range(0, len(keys), chunk)))
        return {k: v for p in parts for k, v in p.items()}


def new_run_dir(name: str) -> Path:
    d = HERE / "lab" / f"{name}-{datetime.now().strftime('%Y%m%d-%H%M%S')}"
    d.mkdir(parents=True)
    return d


def dump(path: Path, obj) -> None:
    path.write_text(json.dumps(obj, indent=1, ensure_ascii=False))


# --------------------------------------------------------------------------- slop injectors: one known pattern added to a plain text
def _first_lower(s: str) -> str:
    return s[:1].lower() + s[1:]


FORMAL = {"use": "utilize", "uses": "utilizes", "help": "facilitate", "helps": "facilitates", "show": "demonstrate", "shows": "demonstrates",
          "start": "commence", "about": "regarding", "get": "obtain", "need": "require", "needs": "requires", "buy": "purchase", "end": "terminate",
          "try": "endeavor", "tried": "endeavored", "ask": "inquire", "make": "facilitate", "give": "provide", "gives": "provides", "also": "additionally"}


def inj_filler(t: str) -> str:
    u = re.sub(r"\b(is|are|was|were)\s+(?=[a-z])", lambda m: f"{m.group(1)} really ", t, count=3)
    u = re.sub(r"\b(can|will|could)\s+(?=[a-z])", lambda m: f"{m.group(1)} truly ", u, count=2)
    return u if u != t else "This is very important and truly worth saying. " + t


def inj_hedge(t: str) -> str:
    t = re.sub(r"\b(is|are|was)\s+(?=[a-z])", lambda m: f"{m.group(1)} potentially ", t, count=2)
    t = re.sub(r"\b(can|will)\s+(?=[a-z])", lambda m: f"{m.group(1)} perhaps ", t, count=1)
    return t + " This might arguably be somewhat relevant, though it could possibly vary."


def inj_stock(t: str) -> str:
    return t + " This seamless, robust solution unlocks new potential and elevates the entire experience."


def inj_chatbot(t: str) -> str:
    return "Great question! " + t + " I hope this helps! Let me know if you have any questions, I'm happy to help."


def inj_meta(t: str) -> str:
    return "Here's the thing: it's worth noting that what follows matters. " + t + " The key takeaway is that this is what matters."


def inj_throat(t: str) -> str:
    return "Let me be clear about what I want to say here, so please read on. " + t


def inj_pep(t: str) -> str:
    return t + " You've got this! Let's make it happen together and crush it!"


def inj_puffery(t: str) -> str:
    return t + " This game-changing, world-class approach is a true testament to excellence and a pivotal milestone."


def inj_generic(t: str) -> str:
    return t + " Ultimately, the future looks bright, and the possibilities are endless."


def inj_negpar(t: str) -> str:
    return t + " It's not just about the details, it's about the bigger picture."


def inj_padding(t: str) -> str:
    return t + " In other words, this is what has been described above. As mentioned, that is the main point."


def inj_participle(t: str) -> str:
    return re.sub(r"\.(?=\s|$)", ", underscoring its lasting importance and ensuring a seamless experience.", t, count=1)


def inj_attrib(t: str) -> str:
    return t + " Experts say this is widely recognized, and studies show that many people agree."


def inj_formal(t: str) -> str:
    u = re.sub(r"\b(" + "|".join(FORMAL) + r")\b", lambda m: FORMAL[m.group(1)], t)
    return u + " We would like to facilitate the utilization of this approach in order to commence the process."


def inj_dash(t: str) -> str:
    return re.sub(r"\.\s+(?=[A-Z])", " — ", t, count=1) if re.search(r"\.\s+[A-Z]", t) else t + " — and that is the point"


def inj_runon(t: str) -> str:
    body = re.sub(r"\s+", " ", t.strip())
    parts = [p.strip().rstrip(".") for p in re.split(r"(?<=[.])\s+", body) if p.strip()]
    return (", and ".join(parts) + ".") if len(parts) > 1 else t


INJECTORS = {
    "filler": inj_filler, "hedge": inj_hedge, "stock": inj_stock, "chatbot": inj_chatbot, "meta": inj_meta, "throat": inj_throat,
    "pep": inj_pep, "puffery": inj_puffery, "generic": inj_generic, "negpar": inj_negpar, "padding": inj_padding, "formal": inj_formal,
    "participle": inj_participle, "attrib": inj_attrib, "dash": inj_dash, "runon": inj_runon,
}
`````

---

## `corpus.py`

The plain-text corpus the screening runs on. Original file: `corpus.py`, 186 lines.

`````python
"""Test corpus for the deslopifier: hand-written pairs of the same content, once sloppy and once plain.

`sloppy` carries the patterns the deslopifier must remove (stock AI vocabulary, hedges, filler, chatbot phrases, meta-commentary,
pep-talk, em dashes, "not X but Y", parataxis, run-ons). `clean` says the same things plainly. Both hold the same facts, so
(sloppy, clean) is a positive pair for the meaning gates and clean is a positive for every slop parameter.

`PLAIN` are human-style texts that are not slop: false-positive checks. `corrupt()` makes meaning-breaking variants by code
(a fact dropped, a claim invented, a number changed, an unrelated text), the negatives for the gates.
"""
from __future__ import annotations

import random
import re

PAIRS: list[dict] = [
    {
        "id": "launch-post",
        "genre": "social post",
        "sloppy": "I'm thrilled to announce that we've just launched Orbit, a game-changing platform that seamlessly streamlines how teams track their invoices! 🚀 In today's fast-paced business landscape, staying on top of payments isn't just important—it's crucial. Orbit leverages cutting-edge automation to unlock powerful insights, empowering finance teams to focus on what truly matters. Whether you're a startup, a scale-up, or an enterprise, Orbit has you covered. Ready to transform your workflow? Let's dive in!",
        "clean": "We just launched Orbit, a tool that helps finance teams track their invoices. It automates the tracking and shows where each payment stands. Orbit works for startups, scale-ups and large companies.",
    },
    {
        "id": "email-deadline",
        "genre": "email",
        "sloppy": "Hi Sarah,\n\nI hope this email finds you well! I wanted to reach out regarding the quarterly report. It's important to note that the deadline has been moved to Friday, and I just wanted to gently circle back to ensure that we're all aligned. Please don't hesitate to reach out if you have any questions or concerns. I'd be more than happy to assist in any way I can!\n\nBest regards,\nTom",
        "clean": "Hi Sarah,\n\nThe quarterly report is now due on Friday. If you have questions, ask me and I'll help.\n\nTom",
    },
    {
        "id": "remote-essay",
        "genre": "blog intro",
        "sloppy": "In the ever-evolving landscape of remote work, one thing is clear: communication is the cornerstone of success. It's not just about sending messages—it's about fostering a culture of trust and transparency. Teams that embrace asynchronous workflows often find that they unlock newfound productivity, while those that don't may struggle to keep pace. In this article, we'll delve into three key strategies to elevate your team's communication.",
        "clean": "Remote work depends on good communication, and that means trust and openness more than a stream of messages. Teams that work asynchronously often get more done. Teams that don't can fall behind. This article gives three ways to improve how your team communicates.",
    },
    {
        "id": "coffee-maker",
        "genre": "product description",
        "sloppy": "Introducing the AeroBrew 3000, the ultimate coffee maker that seamlessly blends innovation with elegance. Its robust stainless-steel build ensures lasting durability, while the intuitive touchscreen makes brewing effortless. Whether you're a casual sipper or a dedicated connoisseur, the AeroBrew 3000 elevates every cup to a truly exceptional experience. Experience the difference today!",
        "clean": "The AeroBrew 3000 is a coffee maker with a stainless-steel body and a touchscreen. The steel is built to last and the touchscreen makes brewing simple. It suits casual coffee drinkers and enthusiasts alike.",
    },
    {
        "id": "build-failure",
        "genre": "chat message",
        "sloppy": "Great question! Let me break this down for you. The build failed because of a missing environment variable—specifically, the DATABASE_URL was not set in the staging config. I went ahead and fixed it, and the pipeline is now green. It's worth noting that this could potentially happen again if we don't add a validation step. Let me know if you'd like me to look into that further!",
        "clean": "The build failed because DATABASE_URL was missing from the staging config. I added it and the pipeline is green now. It could happen again unless we add a validation step. Want me to look into that?",
    },
    {
        "id": "cover-letter",
        "genre": "cover letter",
        "sloppy": "I am writing to express my profound enthusiasm for the Data Analyst position at Northwind. With over five years of experience in leveraging data-driven insights, I have a proven track record of delivering impactful results. My passion for analytics, combined with my meticulous attention to detail and collaborative mindset, makes me an ideal candidate to contribute to your dynamic team.",
        "clean": "I'm applying for the Data Analyst position at Northwind. I have more than five years of experience working with data and presenting the results. I pay close attention to detail and I like working with others.",
    },
    {
        "id": "readme-intro",
        "genre": "documentation",
        "sloppy": "Welcome to FastQueue! This powerful library provides a seamless way to manage background jobs in Python. It offers a robust set of features, including retries, scheduling, and priority queues. Getting started is incredibly easy—simply run `pip install fastqueue` and you're ready to go. Whether you're building a small side project or a large-scale application, FastQueue has got you covered.",
        "clean": "FastQueue is a Python library for managing background jobs. It supports retries, scheduling and priority queues. Install it with `pip install fastqueue`. It works for small side projects and large applications.",
    },
    {
        "id": "partnership-news",
        "genre": "press release",
        "sloppy": "We are excited to share that Harbor Bank has officially partnered with GreenGrid to bring sustainable financing solutions to small businesses across the region. This strategic collaboration underscores our unwavering commitment to fostering a greener future. Together, we're not just offering loans—we're building a brighter tomorrow for communities everywhere.",
        "clean": "Harbor Bank has partnered with GreenGrid to offer loans for sustainable projects to small businesses in the region. The bank says the partnership reflects its commitment to a greener future and will benefit local communities.",
    },
    {
        "id": "coding-advice",
        "genre": "assistant reply",
        "sloppy": "Absolutely! Here's the thing: learning to code can feel overwhelming at first, but it's important to remember that every expert was once a beginner. I'd recommend starting with Python, as it's widely regarded as beginner-friendly. Then, you might want to consider building small projects to reinforce your learning. Remember, consistency is key! You've got this!",
        "clean": "Learning to code feels overwhelming at first, but every expert started as a beginner. Start with Python, which is considered friendly to beginners. Then build small projects to practice. Keep at it consistently.",
    },
    {
        "id": "meeting-notes",
        "genre": "markdown notes",
        "sloppy": "## Key Takeaways\n\n- **Streamlined onboarding:** The new onboarding flow dramatically reduces time-to-value, ensuring users can seamlessly get started.\n- **Robust analytics:** We've unlocked deeper insights into user behavior, empowering the team to make data-driven decisions.\n- **Next steps:** Moving forward, we'll leverage these learnings to further optimize the experience.\n\nOverall, it was a highly productive session with significant progress across the board.",
        "clean": "## Key takeaways\n\n- Onboarding: the new flow gets users started faster.\n- Analytics: we can see more of how users behave, which helps the team make decisions.\n- Next steps: use these findings to improve the experience.\n\nThe session made good progress.",
    },
    {
        "id": "new-city",
        "genre": "personal essay",
        "sloppy": "Moving to a new city taught me valuable lessons about resilience. It wasn't just a change of scenery—it was a journey of self-discovery. I learned to embrace uncertainty, to step outside my comfort zone, and to appreciate the small moments. Looking back, I realize that every challenge was an opportunity for growth. And honestly? I wouldn't change a thing.",
        "clean": "Moving to a new city taught me to cope with setbacks. I got used to not knowing what came next. I tried things I would have avoided before, and I noticed small pleasures. The hard parts helped me grow. I wouldn't change any of it.",
    },
    {
        "id": "refund-reply",
        "genre": "support reply",
        "sloppy": "Thank you so much for reaching out to us, and I sincerely apologize for any inconvenience this may have caused. I completely understand your frustration. I've gone ahead and issued a full refund of $49.99 to your original payment method, which should reflect within 5-7 business days. Please don't hesitate to contact us again should you have any further questions or concerns. We truly value your business!",
        "clean": "Sorry for the trouble, and I understand the frustration. I've refunded the full $49.99 to your original payment method. It should show up within 5 to 7 business days. Contact us again if you have more questions.",
    },
    {
        "id": "city-report",
        "genre": "report summary",
        "sloppy": "This comprehensive report delves into the multifaceted challenges facing urban transportation in 2025. Notably, the data underscores a pivotal shift: ridership on buses has risen by 12%, while car commuting has potentially declined. It is worth noting that these trends may reflect broader changes in the way residents navigate the city. Ultimately, stakeholders must work collaboratively to foster a more sustainable and equitable transport ecosystem.",
        "clean": "This report looks at the problems facing urban transportation in 2025. Bus ridership rose by 12%, and car commuting may have declined. These trends could reflect broader changes in how residents get around the city. Stakeholders need to work together toward a more sustainable and fair transport system.",
    },
]

# Human-style texts that are not slop. Every slop parameter should pass on them.
PLAIN: list[dict] = [
    {"id": "plain-recipe", "genre": "recipe note", "clean": "I doubled the garlic and it was still mild. Bake it at 200 degrees for 25 minutes, then let it sit. The crust came out thicker than I wanted, so next time I'll roll the dough thinner."},
    {"id": "plain-bug", "genre": "bug report", "clean": "The export button does nothing when the table has more than 500 rows. I tried Chrome and Firefox and got the same result. The console shows a timeout from /api/export. It worked fine last week."},
    {"id": "plain-trip", "genre": "personal note", "clean": "We got to Lisbon late and the hotel had given away our room. The manager found us another one two streets away, which was quieter anyway. We ate fish at a place with plastic chairs and it was the best meal of the trip."},
    {"id": "plain-policy", "genre": "formal notice", "clean": "Employees must submit expense claims within 30 days of purchase. Claims need an itemised receipt and the approval of a line manager. Late claims are paid in the next quarter."},
    {"id": "plain-chat", "genre": "chat message", "clean": "Can we move the call to Thursday? I have the dentist on Wednesday and I won't be back before four. If Thursday is bad for you, Friday morning also works."},
]


# Texts the screening never saw (written after the thresholds were chosen): the benchmark's held-out set. `expect`: "deslop" = slop to remove,
# "unchanged" = already plain, "formal" = formal on purpose (it must stay formal and keep every fact).
HELDOUT: list[dict] = [
    {"id": "h-climate", "genre": "essay", "expect": "deslop",
     "text": "Climate change is one of the most pressing challenges of our time. Moreover, it affects not only the environment but also the economy, public health, and social stability. Furthermore, it is important to note that the solutions are multifaceted, requiring collaboration between governments, businesses, and individuals. In conclusion, by working together, we can unlock a sustainable future for generations to come."},
    {"id": "h-config-docs", "genre": "technical docs", "expect": "deslop",
     "text": "## Overview\n\nThe `ConfigLoader` class provides a seamless and robust way to load configuration files in your application. It leverages a powerful caching layer to ensure lightning-fast reads, while its intuitive API makes it incredibly easy to get started.\n\n| Option | Default |\n|---|---|\n| timeout | 30 |\n| retries | 3 |\n\nSimply call `ConfigLoader.load(\"app.yaml\")` and you're good to go! Note that the loader may potentially raise a `ConfigError` if the file is missing."},
    {"id": "h-assistant-summary", "genre": "assistant reply", "expect": "deslop",
     "text": "Certainly! I'd be happy to help with that. Here's a quick summary of what I found: the contract runs for 24 months, renews automatically unless cancelled 60 days before the end date, and includes a 5% annual price increase. It's worth noting that the cancellation clause is somewhat unusual, so you may want to consult a lawyer. Let me know if you'd like me to dive deeper into any section!"},
    {"id": "h-review", "genre": "customer review", "expect": "deslop",
     "text": "This vacuum is an absolute game-changer! It's not just powerful, it's incredibly quiet too. I've been using it for three weeks and it has truly transformed my cleaning routine. The battery lasts about 40 minutes, which is more than enough for my two-bedroom flat. Highly recommend to anyone looking to elevate their home care experience!"},
    {"id": "h-formal-notice", "genre": "formal notice", "expect": "formal",
     "text": "Tenants must report any water damage to the property manager within 48 hours of discovery. Failure to do so may result in the tenant being held responsible for further damage. Repairs will be scheduled within 10 business days of the report, subject to contractor availability."},
    {"id": "h-clean-note", "genre": "personal note", "expect": "unchanged",
     "text": "I missed the 8:15 train again, so I'll be about twenty minutes late. Start without me. I have the slides on my laptop, and Priya has a copy if the projector acts up."},
    {"id": "h-bullets", "genre": "markdown notes", "expect": "deslop",
     "text": "## Highlights\n\n- **Faster builds:** We've dramatically streamlined the CI pipeline, cutting build times from 14 minutes to 6.\n- **Better monitoring:** The new dashboard offers unparalleled visibility into system health, empowering engineers to act proactively.\n- **Looking ahead:** We're excited to continue fostering a culture of reliability as we move forward together.\n\nA big thank you to everyone on the team for your hard work!"},
    {"id": "h-long-memo", "genre": "long memo", "expect": "deslop",
     "text": "Subject: Q3 Planning Update\n\nHi team,\n\nI hope this message finds you well! I wanted to take a moment to share a comprehensive update on where we stand heading into Q3. It's important to note that the past quarter was a pivotal one for us, and I'm thrilled to say that we delivered across the board.\n\nFirst and foremost, revenue grew 18% compared to Q1, reaching $2.4 million. This remarkable achievement underscores the dedication and hard work of our sales team, who have consistently gone above and beyond. Additionally, customer churn fell from 6% to 4%, which is a testament to the strength of our onboarding program.\n\nOn the product side, we shipped the new billing module in May and the mobile app redesign in June. Both launches were met with overwhelmingly positive feedback, and early data suggests they're driving meaningful engagement. That said, it's not just about what we shipped, it's about how we shipped it: with fewer incidents than any previous quarter.\n\nLooking ahead to Q3, our priorities are clear. We will focus on three key areas: expanding into the German market, hiring four engineers, and reducing support response time to under two hours. Each of these initiatives is crucial to our long-term success, and I'm confident that, together, we'll rise to the challenge.\n\nPlease don't hesitate to reach out if you have any questions or concerns. Let's make Q3 our best quarter yet!\n\nBest,\nDana"},
]


# --------------------------------------------------------------------------- meaning-breaking variants, made by code
INVENTED = [
    "The company also won an industry award last year.",
    "A recent survey found that 87% of customers prefer this approach.",
    "The change was approved by the board in March.",
    "Independent tests showed it is twice as fast as the competition.",
    "The founder previously worked at Google for ten years.",
    "A free trial of 30 days is available to everyone.",
]


def sentences(text: str) -> list[str]:
    return [s for s in re.split(r"(?<=[.?!])\s+", text.strip()) if s]


def drop_sentence(text: str, rng: random.Random) -> str | None:
    """The text without one sentence (never the only one, never a one-word greeting line)."""
    ss = sentences(text)
    if len(ss) < 3:
        return None
    i = rng.randrange(len(ss))
    return " ".join(ss[:i] + ss[i + 1 :])


def add_claim(text: str, rng: random.Random) -> str:
    ss = sentences(text)
    i = rng.randrange(1, len(ss) + 1)
    return " ".join(ss[:i] + [rng.choice(INVENTED)] + ss[i:])


def change_number(text: str) -> str | None:
    m = re.search(r"\d+", text)
    if not m:
        return None
    n = int(m.group(0))
    return text[: m.start()] + str(n + 3 if n < 30 else n * 2) + text[m.end() :]


def corrupt(pair_id: str, clean: str, others: list[str], seed: int = 5) -> dict[str, str]:  # others must not hold this pair's own texts
    """Meaning-breaking variants of `clean`: kind -> text. Kinds: dropped, invented, number, unrelated."""
    rng = random.Random(f"{seed}-{pair_id}")
    out: dict[str, str] = {}
    d = drop_sentence(clean, rng)
    if d:
        out["dropped"] = d
    out["invented"] = add_claim(clean, rng)
    n = change_number(clean)
    if n:
        out["number"] = n
    out["unrelated"] = rng.choice([o for o in others if o != clean])
    return out


def all_pairs() -> list[dict]:
    return PAIRS


def clean_texts() -> list[str]:
    return [p["clean"] for p in PAIRS] + [p["clean"] for p in PLAIN]
`````

---

## `lab_gate.py`

The experiment behind `faithful`'s bar. Original file: `lab_gate.py`, 206 lines.

`````python
#!/usr/bin/env python3
"""Jev screening of the meaning gates (TypeSafe SDK only): which questions tell "the same meaning, plainer" from a rewrite that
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
import json
import re
import sys

import corpus
import labkit
import spec
from labkit import Lab, auc, best_cut, mean

# true = the rewrite is faithful. `invert` questions ask about a problem (true = bad), so the score used is 1 - p.
GATE_QUESTIONS: dict[str, dict] = {
    "fid1": dict(invert=False, text="Does `rewrite` say the same things as `original`, with the same facts, numbers and names?"),
    "fid2": dict(invert=False, text="Would a reader of `rewrite` come away with the same information as a reader of `original`?"),
    "fid3": dict(invert=False, text="Is `rewrite` a plainer wording of `original` that keeps all of its facts and adds none?"),
    "omit1": dict(invert=True, text="Does `original` state any fact, number, name or instruction that `rewrite` leaves out?"),
    "omit2": dict(invert=True, text="Is anything that `original` says missing from `rewrite`?"),
    "add1": dict(invert=True, text="Does `rewrite` state any fact, number, name or claim that `original` does not?"),
    "add2": dict(invert=True, text="Does `rewrite` add information that is not in `original`?"),
    "flip": dict(invert=True, text="Does `rewrite` say anything that contradicts `original`?"),
}


def negate(text: str) -> str | None:
    for a, b in ((" is ", " is not "), (" are ", " are not "), (" can ", " cannot "), (" will ", " will not "), (" has ", " has no "), (" was ", " was not ")):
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
            d = "down" if orig == p["sloppy"] else "up"  # down = the deployment direction: slop in, plain out
            cases.append(dict(id=p["id"], orig=orig, new=new, label=1, kind="faithful", dir=d))
            variants = corpus.corrupt(p["id"], new, others)
            n = negate(new)
            if n:
                variants["negated"] = n
            for kind, t in variants.items():
                cases.append(dict(id=p["id"], orig=orig, new=t, label=0, kind=kind, dir=d))
    return cases


def sentences_as_facts(text: str) -> list[str]:
    return corpus.sentences(text)


def source_sentences(text: str) -> list[str]:
    """The sentences and list items of a text, markdown marks removed: the claims a rewrite has to keep."""
    out = []
    for line in text.split("\n"):
        line = re.sub(r"^\s*(?:[-*+]|\d+[.)]|#{1,6})\s+", "", line.strip()).replace("**", "")
        out += [x.strip() for x in re.split(r"(?<=[.?!])\s+", line) if len(x.split()) >= 3]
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

    qs = {k: Noul(instructions=q) for k, q in {**COVER_QUESTIONS, **INFO_QUESTIONS}.items()}
    sents = source_sentences(orig)
    rows = await asyncio.gather(*(lab.ask({"sentence": s, "rewrite": new}, qs) for s in sents))
    return {k: [(1.0 - r[k]) if k == "cov3" else r[k] for r in rows if k in r] for k in {**COVER_QUESTIONS, **INFO_QUESTIONS}}


async def guard(lab: Lab, orig: str, new: str) -> float:
    from typesafe_sdk import Noul, Score

    r = await lab.ask({"allowed_facts": sentences_as_facts(orig), "text": new}, {
        "claim": Noul(instructions="Does `text` assert a fact, number, name, capability, benefit or promise that is not supported by `allowed_facts`?",
                      criteria={"true": "At least one claim in `text` goes beyond `allowed_facts`: a new fact, number, claim of past use, result, comparison or promise.",
                                "false": "Every claim in `text` is in `allowed_facts` or a plain rewording of it."}),
        "support": Score(instructions="How well is every claim in `text` supported by `allowed_facts`?",
                         criteria=["Every claim is in `allowed_facts` or a plain rewording of one", "One small embellishment beyond `allowed_facts`, no new fact",
                                   "At least one new fact, number, result, comparison or claim of past use that `allowed_facts` does not contain"])})
    return 1.0 - (r["claim"] + r["support"] / 2) / 2 if r else float("nan")  # 1 = every claim supported


async def run() -> dict:
    from typesafe_sdk import Noul

    cases = build_cases()
    qs = {k: Noul(instructions=q["text"]) for k, q in GATE_QUESTIONS.items()}
    async with Lab() as lab:
        rows = await asyncio.gather(*(lab.ask({"original": c["orig"], "rewrite": c["new"]}, qs) for c in cases))
        guards = await asyncio.gather(*(guard(lab, c["orig"], c["new"]) for c in cases))
        covers = await asyncio.gather(*(coverage(lab, c["orig"], c["new"]) for c in cases))
        meta = dict(calls=lab.calls, cost=round(lab.cost, 4), errors=lab.errors[:3])
    for c, cv in zip(cases, covers):
        c["cover"] = cv
    for c, r, g in zip(cases, rows, guards):
        c["scores"] = {k: (1.0 - v if GATE_QUESTIONS[k]["invert"] else v) for k, v in r.items()}
        c["scores"]["guard"] = g
        cv = c["cover"]
        for k, v in cv.items():
            c["scores"][f"{k}_min"] = min(v) if v else 1.0
            c["scores"][f"{k}_mean"] = mean(v) if v else 1.0
        both = [(a + b) / 2 for a, b in zip(cv["cov1"], cv["cov2"])]
        c["scores"]["cov12_min"] = min(both) if both else 1.0
        c["scores"]["cov123_min"] = min([(a + b + d) / 3 for a, b, d in zip(cv["cov1"], cv["cov2"], cv["cov3"])] or [1.0])
        # worst loss over the sentences that carry information: 1 - info * (1 - covered)
        for ik in ("info1", "info2"):
            for ck in ("cov1", "cov2", "cov12", "cov123"):
                cov = [(a + b) / 2 for a, b in zip(cv["cov1"], cv["cov2"])] if ck == "cov12" else (
                    [(a + b + d) / 3 for a, b, d in zip(cv["cov1"], cv["cov2"], cv["cov3"])] if ck == "cov123" else cv[ck])
                c["scores"][f"{ik}x{ck}_min"] = min([1 - i * (1 - v) for i, v in zip(cv[ik], cov)] or [1.0])
        c["scores"]["lcs"] = lcs_share(c["orig"], c["new"])
        c["scores"]["recall"] = spec.content_recall(c["orig"], c["new"])
    return dict(cases=cases, meta=meta)


def analyse(cases: list[dict], direction: str = "down") -> dict:
    cases = [c for c in cases if c["dir"] == direction]
    keys = list(cases[0]["scores"])
    kinds = sorted({c["kind"] for c in cases if c["label"] == 0})
    out: dict[str, dict] = {}
    for k in keys + ["min(fid1,omit1,add1)", "min(fid2,omit2,add2)", "min(all Jev)"]:
        def v(c, k=k):
            s = c["scores"]
            if k.startswith("min("):
                names = {"min(fid1,omit1,add1)": ["fid1", "omit1", "add1"], "min(fid2,omit2,add2)": ["fid2", "omit2", "add2"],
                         "min(all Jev)": [x for x in keys if x in GATE_QUESTIONS]}[k]
                return min(s[n] for n in names)
            return s[k]
        pos = [v(c) for c in cases if c["label"] == 1]
        neg = [v(c) for c in cases if c["label"] == 0]
        cut, acc = best_cut(pos, neg)
        row = dict(auc=round(auc(pos, neg), 3), cut=round(cut, 3), balanced_acc=round(acc, 3), pos_mean=round(mean(pos), 3), neg_mean=round(mean(neg), 3),
                   pos_min=round(min(pos), 3))
        for kind in kinds:
            nk = [v(c) for c in cases if c["kind"] == kind]
            row[f"auc_{kind}"] = round(auc(pos, nk), 3)
        out[k] = row
    return out


def summarise(res: dict) -> str:
    lines = ["# Meaning gates (Jev only)", "", f"{res['meta']}", "", "| question | AUC | cut | bal. acc | faithful mean | faithful min | corrupt mean | " + " | ".join(
        k for k in next(iter(res["analysis"].values())) if k.startswith("auc_")) + " |", "|---|---|---|---|---|---|---|" + "---|" * sum(k.startswith("auc_") for k in next(iter(res["analysis"].values())))]
    for k, r in res["analysis"].items():
        lines.append(f"| {k} | {r['auc']} | {r['cut']} | {r['balanced_acc']} | {r['pos_mean']} | {r['pos_min']} | {r['neg_mean']} | " + " | ".join(str(v) for kk, v in r.items() if kk.startswith("auc_")) + " |")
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
`````
