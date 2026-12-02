# deslopify-me

deslopify-me edits formulaic, machine-sounding prose and keeps what it says. Writer models propose edits. TypeSafe Jev judges each one with typed questions. Code decides which edit replaces the text.

A result passes only when all 31 parameters reach their own floors, the meaning audit passes in both directions, and the assembled document passes final validation. A high mean never counts. When no edit can pass without changing the meaning, the original is kept.

**Documentation: [nicolas-found42.github.io/deslopify-me](https://nicolas-found42.github.io/deslopify-me/)**

![The run screen: the best text as a word diff, its 31 parameters, and the writers at work](docs/assets/tui-run.svg)

## Start

You need Python 3.11 or later, [uv](https://docs.astral.sh/uv/), and `OPENROUTER_API_KEY` exported in `~/.zshenv`. The judge runs on OpenRouter.

```sh
uv sync --locked
uv run deslop.py                                  # the app: build a writer team, paste a text, run
uv run deslop.py draft.md -o edited.md --budget 0.10
```

- [Quick start: the app](docs/quick-start/app.md) and [Quick start: the CLI](docs/quick-start/cli.md).
- [Learn](docs/learn/why.md) teaches the concepts in order: writers and the judge, parameters and floors, units, tries, the search, acceptance.
- [Guides](docs/guides/academic-paper.md) each do one task, such as [checking an edit offline](docs/guides/check-an-edit-offline.md) or [finding out why a run did not pass](docs/guides/why-a-run-did-not-pass.md).
- [Reference](docs/reference/cli.md) covers every option, key, parameter, outcome, event, provider and file.

The floors are provisional policy choices, not validated guarantees. [Calibration](docs/learn/calibration.md) explains how they get evidence. deslopify-me does not check whether a source is true or who wrote it. Input text goes to the configured judge and writer providers, and run folders keep it.

## Develop

```sh
uv run --locked pytest -q                        # offline tests, with fake judges and writers
uv run python docs/build.py check                # the docs checks: examples, coverage, cross-links, links, redirects
uv run python docs/build.py build                # the site, into _site/
uv run python docs/screenshots.py                # regenerate the TUI screenshots in docs/assets
```

The docs site is built from `docs/` and deployed to GitHub Pages from `main` by `.github/workflows/pages.yml`. The docs checks run in CI with the tests. After adding or renaming a page or heading, run `uv run python docs/build.py urls --write`; a URL that leaves the site needs a line in `docs/redirects.txt`. [docs/notes/](docs/notes/README.md) keeps the design notes and history behind the current behaviour.

With an approved API budget, `uv run --locked python tests/live_academic.py runs/academic-probe` runs the opt-in live probes on synthetic passages. They cost money and retain raw answers.

## Code map

| file | owns |
|---|---|
| `deslop.py` | the command line; opens the app |
| `app.py`, `tui.py` | the Textual app and the run dashboard |
| `runner.py` | starting a run, remembered settings |
| `engine.py` | the search loop, the judge requests, writers, reports and events |
| `evaluation.py` | typed evidence and the acceptance contract |
| `battery.py`, `slop_candidates.py`, `make_battery.py` | the parameters, their floors and the versioned battery |
| `preservation.py`, `spec.py`, `units.py` | protected material, the meaning audit, exact checks and unit splitting |
| `providers.py` | providers, model listings and prices |
| `observe.py`, `watch.py` | explaining a run from its events, and the live watcher |
| `bench.py` | the benchmark |
| `calibration.py`, `calibration_plan.py`, `corpus_floors.py` | calibration and proxy floors |

The legacy corpus and lab scripts (`corpus.py`, `lab_*.py`, `labkit.py`) remain exploratory tools. The five reference projects under [reference-projects/](reference-projects/README.md) are independent clones, not dependencies.
