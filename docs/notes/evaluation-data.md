# External evaluation data

Downloaded corpora live in `data/external/` (git-ignored, checkout-local). Nothing in them is a calibration label for the 31 parameters: no public dataset grades these specific defects. They supply realistic text for three jobs.

| Job | What the corpus gives | What it cannot give |
|---|---|---|
| Clean-text false positives | Human-written passages across genres, so each parameter's false-positive rate on text that should pass can be measured at the scale `calibration.py plan` asks for (~1,600 clean passages for a 0.19% budget). | Proof that every human passage is slop-free; humans write stock phrases too. Treat "human" as a strong prior, not a label. |
| Meaning-audit and writer tests | AI text paired with expert human edits: realistic "acceptable rewrite" cases. Meaning-breaking cases are generated from them (dropped claim, changed number, reversed stance), as in the contrast set. | Pure style edits: some expert edits also correct facts, so a pair is not automatically meaning-equivalent. |
| Writer benchmarks | Thousands of AI outputs to de-slop, across task types. | A pass/fail answer key. |

The [DAIGT v4 metadata](../../data/provenance/daigt-v4.json) records the source dataset and its constituent licenses.

## Beemo

- Source: <https://huggingface.co/datasets/toloka/beemo> (paper <https://arxiv.org/abs/2411.04032>), MIT licence, not gated.
- File: `data/external/beemo/train-00000-of-00001.parquet`, 8.3 MB, SHA-256 `5df88f7941e873db3c6e2be4e4085db50fa824f7fc626685f0e317e935a188db`, downloaded 2026-12-01.
- 2,187 rows. Columns: `id, category, model, prompt_id, prompt, model_output, human_output, human_edits, llama-3.1-70b_edits, gpt-4o_edits`.
- Categories: Generation 585, Rewrite 525, Open QA 483, Summarize 389, Closed QA 205. Median `model_output` length 141 words.
- Use: `model_output` is AI text to de-slop; `human_edits` is an expert's edit of it; `human_output` is a separately human-written answer to the same prompt (clean-text candidates).

Reading it needs `pyarrow`, which is not a project dependency: `uv run --no-project --with pyarrow python ...`.

## MAGE (DeepfakeTextDetect)

- Source: <https://huggingface.co/datasets/yaful/MAGE>, Apache-2.0, not gated. Downloaded 2026-12-01.
- Files in `data/external/mage/`, with SHA-256:

| File | Size | SHA-256 |
|---|---|---|
| `train.csv` | 404 MB | `07b95008964d6be412aa764aa1e515d652c345305cebc522a7612c6015ba373a` |
| `valid.csv` | 72 MB | `005e200957a4da551c8ac37079f43811db9c32f5141e3bdabb1caa257588691f` |
| `test.csv` | 72 MB | `dcb8a8a8de1459d382ac2da5e0f1c39452e8bc47d186d7393f3ed4308f762ac7` |

- Columns `text, label, src`. The header has a UTF-8 BOM, so open with `encoding='utf-8-sig'`. **`label` 1 = human, 0 = machine.** `src` names the domain and generator (`yelp_human`, `xsum_machine_continuation_gpt-3.5-trubo`, …).
- `train.csv`: 319,071 rows, 93,318 human (median 121 words).
- **17,576 human rows are 150–250 words**, by domain: Yelp reviews 5,848, ELI5 answers 3,329, SQuAD/Wikipedia 2,856, scientific writing 2,248, CMV arguments 1,190, XSum news 1,039, WritingPrompts stories 1,008, TL;DR 58. Most sources predate ChatGPT.
- Use: the clean-text pool for false-positive measurement. Keep each source document in one split (family), and treat machine rows as likely-slop inputs for writer benchmarks.

## Considered and not downloaded

- RAID (<https://huggingface.co/datasets/liamdugan/raid>, MIT): the best multi-domain detector benchmark, but `train.csv` is 11.8 GB with mostly machine text. MAGE covers the same need at 5% of the size.
- DAIGT v2 on Kaggle (`thedrcat/daigt-v2-train-dataset`): about 26k pre-2022 human student essays and about 19k AI essays, 102 MB. Kaggle reports no licence, so it was not downloaded. The essays come from PERSUADE 2.0 (`nbroad/persaude-corpus-2`, CC-BY-NC-SA-4.0), which is fine for local evaluation if essays are needed.
- PAWS, MRPC, ASSET and SimpEval: human meaning labels, but single sentences, not 150–250-word passages.
