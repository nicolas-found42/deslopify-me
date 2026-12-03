"""Reproduce the numbers quoted in docs/notes/parameters/ by calling the project's own scorers. No API calls.

Run from anywhere:   python3 -I docs/notes/parameters/verify_examples.py

It imports `spec` from src/policy (the live code), not from the snapshot copies in the code-*.md files, so a failure here means
the documentation has drifted from the code.
"""
import sys
from pathlib import Path

ROOT = next(p for p in Path(__file__).resolve().parents if (p / "src/policy/spec.py").exists())
sys.path.insert(0, str(ROOT / "src"))
from policy import spec  # noqa: E402

if "lex_stock" not in spec.COMPUTED:
    # The numbers below belong to the historical rubric-2.0 pages; rubric 3.0 merged lex_stock, lex_phrase and negpar_rx.
    print("verify_examples.py checks the historical rubric-2.0 example; the current rubric is in docs/notes/parameters/README.md.")
    raise SystemExit(0)

INPUT = ("In today's fast-paced digital landscape, it's worth noting that our Q3 rollout of the new billing system, which cut invoice errors "
         "from 4.2% to 0.9% across 1,800 customers, isn't just a technical upgrade — it's a testament to how a holistic, robust approach can "
         "unlock seamless efficiency and delve into the intricate tapestry of customer trust, ultimately paving the way for an exciting future!")
OUTPUT = "Our Q3 rollout of the new billing system reduced invoice errors from 4.2% to 0.9% for 1,800 customers."

# the report's `input` column for the 11 computed parameters (runs/20261130-211215/report.md)
EXPECTED_IN = {"len_sentence": 0.00, "conj": 1.00, "and_chain": 1.00, "commas": 0.49, "staccato": 1.00, "splice": 1.00,
               "dash": 0.79, "bang": 0.79, "lex_stock": 0.00, "lex_phrase": 0.59, "negpar_rx": 0.79}
# the judged parameters and `faithful`, copied from the same report (Jev answers; cannot be recomputed offline)
JEV_IN = [0.97, 0.97, 0.03, 0.46, 0.56, 0.03, 0.02, 0.77, 0.07, 0.12, 0.07, 0.02, 0.01, 0.84, 0.13, 0.18]
JEV_OUT = [0.97, 0.98, 0.97, 0.98, 0.97, 0.97, 0.98, 0.94, 0.96, 0.93, 0.40, 0.97, 0.95, 0.96, 0.92, 0.43]
FAITHFUL_IN, FAITHFUL_OUT = 1.00, 0.73

ok = True


def check(label: str, got, want) -> None:
    global ok
    good = abs(got - want) < 0.006 if isinstance(want, float) else got == want
    ok &= good
    print(f"{'ok ' if good else 'BAD'} {label}: got {got!r}, expected {want!r}")


print("-- computed scores on the input")
for pid, want in EXPECTED_IN.items():
    check(pid, round(spec.COMPUTED[pid](INPUT), 2), want)
print("-- computed scores on the output (all clean)")
for pid in EXPECTED_IN:
    check(pid, round(spec.COMPUTED[pid](OUTPUT), 2), 1.0)

print("-- what the code found")
check("stock hits", len(spec.stock_hits(INPUT)), 10)
check("phrase hits", len(spec.phrase_hits(INPUT)), 2)
check("negpar hits", len(spec.negpar_hits(INPUT)), 1)
check("commas in the sentence (incl. the one in 1,800)", [s.count(",") for s in spec.prose_sentences(INPUT)][0], 6)
check("words in the sentence", len(spec.prose_sentences(INPUT)[0].split()), 64)
check("numbers protected", spec.numbers(INPUT), ["4.2%", "0.9%", "1,800"])
check("names protected", spec.names(INPUT), {"Q3"})
check("spec.check(output, source) problems", spec.check(OUTPUT, spec.Source.of(INPUT)), [])

print("-- grades (mean over 28 parameters)")
check("input grade", round((sum(EXPECTED_IN.values()) + FAITHFUL_IN + sum(JEV_IN)) / 28, 3), 0.489)
check("output grade", round((11 * 1.0 + FAITHFUL_OUT + sum(JEV_OUT)) / 28, 3), 0.929)

print("-- documented edge cases")
check("26-word sentence", round(spec.COMPUTED["len_sentence"](" ".join(["w"] * 26) + "."), 2), 0.79)
check("25-word sentence", spec.COMPUTED["len_sentence"](" ".join(["w"] * 25) + "."), 1.0)
check("9 'and' in a 220-word unit still passes (>= 0.80)", spec.COMPUTED["and_chain"]("word " * 210 + "and " * 9 + "end.") >= 0.80, True)
check("curly apostrophe hides 'it’s worth noting'", spec.phrase_hits("It’s worth noting that this works."), [])
check("straight apostrophe finds it", len(spec.phrase_hits("It's worth noting that this works.")), 1)
check("en dash in a numeric range is counted", spec.n_dashes("pages 10–20"), 1)
check("'game changer' with a space is not matched", bool(spec.STOCK_RX.search("game changer")), False)

print("\nALL OK" if ok else "\nMISMATCH: the docs and the code disagree")
sys.exit(0 if ok else 1)
