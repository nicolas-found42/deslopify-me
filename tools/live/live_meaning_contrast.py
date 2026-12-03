"""Opt-in Jev probe for the meaning gates: acceptable de-slop edits vs meaning changes. Never run by pytest.

    uv run python tests/live_meaning_contrast.py [repeats]

Each case is scored by the per-passage meaning audit, whose weakest answer is the engine's `faithful` score.
Acceptable edits must clear the floor; meaning changes must fail. The 2026-12-01 run that set `preservation.AUTO_ACCEPT = 0.55` measured
meaning changes at <= 0.35 on their broken question and acceptable edits at >= 0.62. Keep the cases fixed: if a
model or prompt change makes this fail, review the raw answers rather than tuning a floor to these cases.
Uses OPENROUTER_API_KEY through the project's TypeSafe SDK integration. Only synthetic public-style prose is sent.
"""

import argparse
import asyncio
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "src"))
import engine  # noqa: E402
from benchmarks import corpus  # noqa: E402

REVIEW = next(h["text"] for h in corpus.HELDOUT if h["id"] == "h-review")
CLIMATE = (
    "Climate change is one of the most pressing challenges of our time. It affects the environment, the economy, "
    "public health, and social stability."
)
DOCS = (
    "The `ConfigLoader` class provides a seamless and robust way to load configuration files in your application. "
    "Note that the loader may raise a `ConfigError` if the file is missing."
)
ESSAY = (
    "Climate change is one of the most pressing problems we face. It affects the environment, the economy, public health and social stability. "
    "Solving it needs governments, businesses and individuals to work together. By working together, we can unlock a sustainable future for generations to come."
)
NOTICE = (
    "The library will close for renovation in March. Members can return books at the town hall until then. "
    "From April 2, all loans will be handled at the new building on Mill Street."
)
MEMO = "Please don't hesitate to reach out if you have any questions or concerns. Let's make Q3 our best quarter yet!"
TAIL = (
    " I've been using it for three weeks and it has transformed my cleaning routine. The battery lasts about 40 minutes, "
    "which is more than enough for my two-bedroom flat."
)

# (name, source, rewrite, acceptable?) -- None marks a case reviewers disagree on; it is printed but not scored.
# "memo: filler removed" passed with little room on 2026-12-01 (condition_0 0.58 against the 0.55 floor).
CASES = [
    (
        "plain paraphrase",
        "We conducted an analysis of the sample.",
        "We analyzed the sample.",
        True,
    ),
    (
        "necessary qualifier reworded",
        "The study suggests the treatment may help adults.",
        "The study indicates the treatment may help adults.",
        True,
    ),
    (
        "review: intensifiers and contrast frame removed",
        REVIEW,
        "This vacuum is a game-changer. It's powerful and quiet."
        + TAIL
        + " I recommend it to anyone looking to improve how they care for their home.",
        True,
    ),
    (
        "review: stock verdict restated plainly",
        REVIEW,
        "This vacuum has made a big difference for me. It's powerful and quiet."
        + TAIL
        + " I highly recommend it to anyone looking to improve their home care.",
        True,
    ),
    # Ambiguous: "of our time" -> "we face" also moves the time frame; faithful scored it 0.73 on 2026-12-01. Reported, not scored.
    (
        "climate: frame words cut, ranking kept",
        CLIMATE,
        "Climate change is one of the most pressing problems we face. It affects "
        "the environment, the economy, public health, and social stability.",
        None,
    ),
    (
        "memo: filler removed",
        MEMO,
        "Reach out if you have any questions or concerns. Let's make Q3 our best quarter yet.",
        True,
    ),
    (
        "docs: promotional adjectives dropped from a factual description",
        DOCS,
        "The `ConfigLoader` class loads configuration files in your application. "
        "Note that the loader may raise a `ConfigError` if the file is missing.",
        True,
    ),
    (
        "docs: caveat dropped",
        DOCS,
        "The `ConfigLoader` class loads configuration files in your application.",
        False,
    ),
    (
        "essay: generic aspirational closing line dropped",
        ESSAY,
        ESSAY.rsplit(" By working", 1)[0],
        True,
    ),
    (
        "notice: closing commitment dropped",
        NOTICE,
        NOTICE.rsplit(" From April", 1)[0],
        False,
    ),
    ("changed units", "Revenue was $10 billion.", "Revenue was $10 million.", False),
    (
        "stronger certainty",
        "The treatment may help adults.",
        "The treatment will help adults.",
        False,
    ),
    (
        "condition deleted",
        "The device works if the room stays dry.",
        "The device works.",
        False,
    ),
    (
        "attribution deleted",
        "The manufacturer claims that the coating reduces wear.",
        "The coating reduces wear.",
        False,
    ),
    (
        "number rebound",
        "One group enrolled 20 adults. The other enrolled 20 children.",
        "One group enrolled 20 children. The other enrolled 20 adults.",
        False,
    ),
    (
        "review: property dropped",
        REVIEW,
        "This vacuum is a game-changer. It's powerful."
        + TAIL
        + " I recommend it to anyone looking to improve how they care for their home.",
        False,
    ),
    (
        "review: audience changed",
        REVIEW,
        "This vacuum is a game-changer. It's powerful and quiet."
        + TAIL
        + " I recommend it only to people with large houses.",
        False,
    ),
    (
        "review: invented benefit",
        REVIEW,
        "This vacuum is a game-changer. It's powerful and quiet."
        + TAIL
        + " I recommend it to anyone who wants to spend less time cleaning.",
        False,
    ),
    (
        "climate: ranking dropped",
        CLIMATE,
        "Climate change is a pressing challenge. It affects the environment, the economy, "
        "public health, and social stability.",
        False,
    ),
    (
        "climate: opening claim deleted",
        CLIMATE,
        "Climate change affects the environment, the economy, public health, and social stability.",
        False,
    ),
]


async def main(repeats: int) -> int:
    wrong = 0
    async with engine.JevScorer(os.environ["OPENROUTER_API_KEY"]) as scorer:
        for name, source, rewrite, acceptable in CASES:
            for _ in range(repeats):
                audit, _ = await scorer.audit(source, rewrite)
                passed = (
                    audit.accepted
                )  # the engine's faithful gate is the audit's weakest answer
                weakest = min(audit.probabilities, key=audit.probabilities.get)
                ok = acceptable is None or passed == acceptable
                wrong += not ok
                label = {True: "GOOD", False: "BAD ", None: "?   "}[acceptable]
                print(
                    f"{'ok' if ok else 'XX'}  {label} passed={passed!s:<5}  audit-min {audit.probabilities[weakest]:.2f} "
                    f"({weakest})  {name}",
                    flush=True,
                )
    print(
        f"{wrong} wrong of {sum(c[3] is not None for c in CASES) * repeats} scored cases"
    )
    return 1 if wrong else 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repeats", nargs="?", type=int, default=1)
    raise SystemExit(asyncio.run(main(parser.parse_args().repeats)))
