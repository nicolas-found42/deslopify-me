#!/usr/bin/env python3
"""Explore wording on synthetic diagnostic cases; never generate production floors.

Commands: lab_slop.py screen|prefix|noise. These commands make paid Jev requests
when explicitly run. They write labeled diagnostic results and raw evidence.
Production calibration is the separate, offline calibration.py workflow.
"""

from __future__ import annotations

import asyncio
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "src"))

from benchmarks import corpus, labkit
from benchmarks.labkit import INJECTORS, Lab, auc, mean
from policy.slop_candidates import CANDIDATES

HERE = Path(__file__).parent
PREFIXES = {"none": "", "writing": "`text` is a piece of writing. "}
# Development prompts may be tried here. Neither select() nor make_battery.py
# can substitute these for the reviewed approval rubric.
EXPERIMENTAL_PHRASINGS: dict[str, list[str]] = {}


def candidates():
    return {
        pid: {
            **spec,
            "phrasings": [
                spec.get("score_q") or spec["phrasings"][0],
                *EXPERIMENTAL_PHRASINGS.get(pid, []),
            ],
        }
        for pid, spec in CANDIDATES.items()
        if spec["kind"] != "gate"
    }


def question(spec, index, prefix=""):
    from typesafe_sdk import Noul, Score

    instructions = prefix + spec["phrasings"][index]
    if spec["kind"] == "score":
        return Score(instructions=instructions, criteria=list(spec["levels"]))
    return Noul(instructions=instructions, criteria=spec["criteria"])


def all_questions(prefix=""):
    return {
        f"{pid}#{index}": question(spec, index, prefix)
        for pid, spec in candidates().items()
        for index in range(len(spec["phrasings"]))
    }


def accepted_levels():
    return {
        f"{pid}#{index}": tuple(spec["acceptable_levels"])
        for pid, spec in candidates().items()
        if spec["kind"] == "score"
        for index in range(len(spec["phrasings"]))
    }


def norm(spec, value):
    # Score already means P(acceptable levels), not its normalized expectation.
    return value


def corpus_texts():
    clean = [(p["id"], p["clean"]) for p in corpus.PAIRS + corpus.PLAIN]
    texts = {f"clean:{pid}": text for pid, text in clean}
    texts.update({f"sloppy:{p['id']}": p["sloppy"] for p in corpus.PAIRS})
    for name, inject in INJECTORS.items():
        for pid, text in clean:
            texts[f"inj-{name}:{pid}"] = inject(text)
    return texts


async def score_all(lab, text, questions, prefix_name="none"):
    return await lab.ask_many(
        {
            "text": text,
            "original": text,
            "profile": "general",
            "audience": "source",
            "purpose": "synthetic diagnostic; no human gold labels",
            "allowed_terms": [],
        },
        questions,
        acceptable_levels=accepted_levels(),
    )


def select(scores):
    """Diagnostic wording rankings only; no floors, optional flags or removals."""
    clean = [key for key in scores if key.startswith("clean:")]
    result = {}
    for pid, spec in candidates().items():
        rows = []
        for index, phrasing in enumerate(spec["phrasings"]):
            key = f"{pid}#{index}"
            pos = [scores[k][key] for k in clean]
            negatives = (
                [f"inj-{spec['inject']}:{k.split(':', 1)[1]}" for k in clean]
                if spec["inject"]
                else [k for k in scores if k.startswith("sloppy:")]
            )
            neg = [scores[k][key] for k in negatives]
            rows.append(
                {
                    "id": pid,
                    "qk": key,
                    "phrasing": phrasing,
                    "auc": auc(pos, neg),
                    "plain_mean": mean(pos),
                    "neg_mean": mean(neg),
                    "threshold": None,
                    "required": True,
                    "calibration_status": "diagnostic_only",
                }
            )
        best = max(rows, key=lambda row: (row["auc"], row["plain_mean"]))
        result[pid] = {
            **best,
            "note": "Same synthetic development cases; not independent validation or permission to alter approval.",
        }
    return result


async def screen(lab, out):
    texts, questions = corpus_texts(), all_questions()
    answers = await asyncio.gather(
        *(score_all(lab, text, questions) for text in texts.values())
    )
    scores = dict(zip(texts, answers))
    labkit.dump(out / "scores.json", scores)
    diagnostics = select(scores)
    labkit.dump(out / "wording-diagnostics.json", diagnostics)
    return diagnostics


def summarise(results):
    lines = [
        "# Synthetic wording diagnostics",
        "",
        "These templated cases are not human-labeled calibration. No production floor or required flag changes.",
        "A high AUC on repeated injected templates is not evidence of deployment performance.",
        "",
        "| parameter | synthetic AUC | clean-style mean | injected/sloppy mean |",
        "|---|---:|---:|---:|",
    ]
    for pid, row in results.items():
        lines.append(
            f"| {pid} | {row['auc']:.3f} | {row['plain_mean']:.3f} | {row['neg_mean']:.3f} |"
        )
    return "\n".join(lines) + "\n"


async def prefix_test(lab, out):
    texts = corpus_texts()
    results = {}
    for name, prefix in PREFIXES.items():
        questions = all_questions(prefix)
        rows = await asyncio.gather(
            *(score_all(lab, text, questions, name) for text in texts.values())
        )
        results[name] = select(dict(zip(texts, rows)))
    return results


async def noise_test(lab, out, n_texts=8, reps=4):
    import random

    texts = random.Random(2).sample(list(corpus_texts().values()), n_texts)
    questions = all_questions()
    deviations = {key: [] for key in questions}
    for text in texts:
        runs = []
        for run in range(reps):
            order = list(questions)
            random.Random(100 + run).shuffle(order)
            runs.append(await score_all(lab, text, {k: questions[k] for k in order}))
        for key in deviations:
            deviations[key].append(labkit.sd([row[key] for row in runs]))
    return {
        "status": "diagnostic_only",
        "note": "Reordering is a repeatability probe, not an independent verifier or a confidence interval.",
        "mean_standard_deviation": {
            key: mean(values) for key, values in deviations.items()
        },
    }


async def main(which):
    mode = which[0] if which else "screen"
    if mode not in ("screen", "prefix", "noise"):
        raise ValueError("choose screen, prefix or noise")
    out = labkit.new_run_dir(f"slop-diagnostic-{mode}")
    async with Lab() as lab:
        result = await {"screen": screen, "prefix": prefix_test, "noise": noise_test}[
            mode
        ](lab, out)
        labkit.dump(out / "metadata.json", lab.metadata())
        labkit.dump(out / "requests.json", lab.records)
        labkit.dump(out / "results.json", result)
        if mode == "screen":
            (out / "summary.md").write_text(summarise(result))
        print(
            f"diagnostic_only: {mode}; {lab.calls} calls; cost ${lab.cost:.4f}; {out}"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(asyncio.run(main(sys.argv[1:])))
