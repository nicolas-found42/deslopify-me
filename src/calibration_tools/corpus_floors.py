#!/usr/bin/env python3
"""Proxy floors from large external corpora: score them, then derive one floor per judged parameter.

    uv run --with pyarrow python corpus_floors.py score  --out data/external/scores/corpus.jsonl [--per-domain 1000]
    uv run python corpus_floors.py floors --scores data/external/scores/corpus.jsonl [--out proxy_floors.json]

Pools (150-250 words; provenance and checksums in docs/notes/evaluation-data.md):
  human   MAGE human passages, all splits, up to --per-domain per genre: text that should pass.
  ai      Beemo instruction-tuned model outputs: text that usually carries AI style.
  edited  Beemo expert edits of those outputs, paired by id and judged against the output they edit.

Floor policy (half A by content hash chooses, half B reports): each parameter's floor is the 2nd percentile of its
human scores on half A, kept inside [0.30, 0.70]. 0.70 is TypeSafe's documented "no defect" line (P(defect) <= 0.30),
so no floor is stricter; 0.30 is its "defect" line, so no floor passes a defect the judge rates >= 0.70.
"Human" is a strong prior, not a label: these are proxy floors. calibration_status stays "pending" until
independently human-labelled per-parameter evidence validates them (calibration.py).
"""

from __future__ import annotations

import argparse
import asyncio
import csv
import hashlib
import json
import os
import random
import statistics
import time
from pathlib import Path

from paths import WORKSPACE as HERE
from policy import battery

DATA = HERE / "data" / "external"
FLOORS_FILE = HERE / "proxy_floors.json"
if not FLOORS_FILE.is_file():
    FLOORS_FILE = battery.BATTERY_FILE.with_name("proxy_floors.json")
POLICY = {
    "percentile": 0.02,
    "min_floor": 0.30,
    "max_floor": 0.70,
    "split": "sha256(text) parity: even=A chooses, odd=B reports",
}


def _words(text: str) -> int:
    return len((text or "").split())


def _key(kind: str, text: str) -> str:
    return kind + ":" + hashlib.sha256(text.encode()).hexdigest()[:16]


def _half(row: dict) -> int:
    return int(row["key"].split(":")[1], 16) % 2


def _sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def pool(per_domain: int, seed: int = 20261201) -> list[dict]:
    rng = random.Random(seed)
    csv.field_size_limit(10**9)
    by_domain: dict[str, dict[str, str]] = {}
    for split in ("train", "valid", "test"):
        with open(
            DATA / "mage" / f"{split}.csv", newline="", encoding="utf-8-sig"
        ) as f:
            for r in csv.DictReader(f):
                if (
                    r["label"] == "1" and 150 <= _words(r["text"]) <= 250
                ):  # label 1 = human in MAGE
                    by_domain.setdefault(r["src"].split("_")[0], {})[r["text"]] = split
    items = []
    for dom, texts in sorted(by_domain.items()):
        chosen = sorted(texts)
        rng.shuffle(chosen)
        items += [
            {"kind": "human", "group": dom, "split": texts[t], "text": t}
            for t in chosen[:per_domain]
        ]
    import pyarrow.parquet as pq  # optional dependency: uv run --with pyarrow

    for r in pq.read_table(DATA / "beemo" / "train-00000-of-00001.parquet").to_pylist():
        out, edit = r["model_output"] or "", r["human_edits"] or ""
        if (
            120 <= _words(out) <= 260
            and 80 <= _words(edit) <= 300
            and out.strip() != edit.strip()
        ):
            items.append(
                {
                    "kind": "ai",
                    "group": r["category"],
                    "pair": str(r["id"]),
                    "text": out,
                }
            )
            items.append(
                {
                    "kind": "edited",
                    "group": r["category"],
                    "pair": str(r["id"]),
                    "text": edit,
                    "source": out,
                }
            )
    return items


async def score(out: Path, per_domain: int, concurrency: int) -> None:
    import engine

    items = pool(per_domain)
    done = set()
    if out.exists():
        done = {
            json.loads(line)["key"]
            for line in out.read_text().splitlines()
            if line.strip()
        }
    todo = [i for i in items if _key(i["kind"], i["text"]) not in done]
    out.parent.mkdir(parents=True, exist_ok=True)
    print(
        f"pool {len(items)}; {len(done)} already scored; {len(todo)} to score",
        flush=True,
    )
    sem, lock, stats, t0 = (
        asyncio.Semaphore(concurrency),
        asyncio.Lock(),
        {"ok": 0, "err": 0, "cost": 0.0},
        time.time(),
    )
    async with engine.JevScorer(os.environ["OPENROUTER_API_KEY"]) as scorer:

        async def one(item):
            async with sem:
                for attempt in range(3):
                    try:
                        records, cost = await scorer.score_detailed(
                            item["text"],
                            original=item.get("source", item["text"]),
                            stage="corpus_floor_study",
                        )
                        break
                    except Exception as e:  # a persistent failure is reported and left unscored, never counted as a pass
                        err = f"{type(e).__name__}: {str(e)[:160]}"
                        await asyncio.sleep(2 * (attempt + 1))
                else:
                    stats["err"] += 1
                    print("ERROR", item["kind"], item["group"], err, flush=True)
                    return
            row = {
                "key": _key(item["kind"], item["text"]),
                **{k: v for k, v in item.items() if k not in ("text", "source")},
                "words": _words(item["text"]),
                "cost": cost,
                "scores": {pid: r.score for pid, r in records.items()},
            }
            async with lock:
                with open(out, "a") as f:
                    f.write(json.dumps(row) + "\n")
                stats["ok"] += 1
                stats["cost"] += cost
                if stats["ok"] % 250 == 0:
                    print(
                        f"{stats['ok']}/{len(todo)} scored, {stats['err']} errors, ${stats['cost']:.3f}, "
                        f"{stats['ok'] / (time.time() - t0):.1f}/s",
                        flush=True,
                    )

        await asyncio.gather(*(one(i) for i in todo))
    print(
        f"done: {stats['ok']} scored, {stats['err']} errors, ${stats['cost']:.3f}",
        flush=True,
    )


def _auc(pos: list[float], neg: list[float]) -> float:
    """P(score of a human text > score of an AI text), ties counted half."""
    merged = sorted([(v, 1) for v in pos] + [(v, 0) for v in neg])
    rank_sum, i = 0.0, 0
    while i < len(merged):
        j = i
        while j < len(merged) and merged[j][0] == merged[i][0]:
            j += 1
        rank_sum += (i + j + 1) / 2 * sum(1 for k in range(i, j) if merged[k][1])
        i = j
    return (rank_sum - len(pos) * (len(pos) + 1) / 2) / (len(pos) * len(neg))


def _quantile(values: list[float], q: float) -> float:
    s = sorted(values)
    return s[max(0, min(len(s) - 1, int(q * len(s))))]


def derive(rows: list[dict]) -> dict:
    from policy import battery

    human = [r for r in rows if r["kind"] == "human"]
    ai = [r for r in rows if r["kind"] == "ai"]
    edited = {r["pair"]: r for r in rows if r["kind"] == "edited"}
    pairs = [(a, edited[a["pair"]]) for a in ai if a["pair"] in edited]
    pids = sorted(human[0]["scores"])
    hA, hB = [r for r in human if _half(r) == 0], [r for r in human if _half(r) == 1]
    aB = [r for r in ai if _half(r) == 1]
    floors, params = {}, {}
    for p in pids:
        raw = _quantile([r["scores"][p] for r in hA], POLICY["percentile"])
        floor = round(min(POLICY["max_floor"], max(POLICY["min_floor"], raw)), 2)
        floors[p] = floor
        delta = [e["scores"][p] - a["scores"][p] for a, e in pairs]
        params[p] = {
            "floor": floor,
            "definition_hash": battery.param_hash(battery.BY_ID[p]),
            "human_p2_A": round(raw, 3),
            "clamped_low": raw < POLICY["min_floor"],
            "human_false_reject_B": round(
                sum(r["scores"][p] < floor for r in hB) / len(hB), 4
            ),
            "ai_flagged_B": round(sum(r["scores"][p] < floor for r in aB) / len(aB), 4),
            "auc_human_vs_ai": round(
                _auc([r["scores"][p] for r in human], [r["scores"][p] for r in ai]), 3
            ),
            "expert_edit_mean_delta": round(statistics.mean(delta), 3)
            if delta
            else None,
        }

    def passall(R):
        return round(
            sum(all(r["scores"][p] >= floors[p] for p in pids) for r in R) / len(R), 4
        )  # noqa: E731

    return {
        "policy": POLICY,
        "rubric_hash": battery.rubric_hash(),
        "judge_model": battery.DEFAULT_JUDGE,
        "corpora": {
            f"{d}/{f.name}": _sha256(f)
            for d in ("mage", "beemo")
            for f in sorted((DATA / d).glob("*"))
            if f.suffix in (".csv", ".parquet")
        },
        "counts": {
            "human": len(human),
            "human_A": len(hA),
            "human_B": len(hB),
            "ai": len(ai),
            "pairs": len(pairs),
        },
        "held_out_pass_all_B": {
            "human": passall(hB),
            "ai": passall(aB),
            "edited": passall([e for _, e in pairs if _half(e) == 1]),
        },
        "parameters": params,
    }


def load_floors(path: Path | None = None) -> dict | None:
    """The derived floors file, or None. Callers check its rubric_hash against the rubric they build."""
    path = FLOORS_FILE if path is None else path
    if not path.exists():
        return None
    return json.loads(path.read_text())


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    sub = ap.add_subparsers(dest="command", required=True)
    s = sub.add_parser("score")
    s.add_argument("--out", type=Path, default=DATA / "scores" / "corpus.jsonl")
    s.add_argument("--per-domain", type=int, default=1000)
    s.add_argument("--concurrency", type=int, default=12)
    f = sub.add_parser("floors")
    f.add_argument("--scores", type=Path, default=DATA / "scores" / "corpus.jsonl")
    f.add_argument("--out", type=Path, default=HERE / "proxy_floors.json")
    args = ap.parse_args(argv)
    if args.command == "score":
        asyncio.run(score(args.out, args.per_domain, args.concurrency))
        return 0
    rows = [
        json.loads(line)
        for line in args.scores.read_text().splitlines()
        if line.strip()
    ]
    result = derive(rows)
    args.out.write_text(json.dumps(result, indent=1) + "\n")
    p = result["parameters"]
    print(
        f"{len(p)} floors from {result['counts']['human']} human / {result['counts']['ai']} AI texts; "
        f"held-out human pass-all {result['held_out_pass_all_B']['human']:.1%}, AI {result['held_out_pass_all_B']['ai']:.1%}"
    )
    print(
        "cannot reach the target even at 0.30:",
        ", ".join(k for k, v in p.items() if v["clamped_low"]),
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
