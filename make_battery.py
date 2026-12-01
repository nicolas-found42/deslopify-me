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
