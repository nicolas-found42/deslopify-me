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
