# deslopify-me

deslopify-me edits text that sounds formulaic. Writers suggest edits. The judge, TypeSafe Jev, checks whether the edits keep the same meaning and measures patterns in the writing.

A parameter is one question about the text. A floor is the lowest score that a parameter accepts. To pass, the result must reach all 31 floors, pass the meaning checks in both directions, and pass the checks on the full document.

**Documentation: [nicolas-found42.github.io/deslopify-me](https://nicolas-found42.github.io/deslopify-me/)**

![The run screen shows the best text, parameter scores, and what the writers are doing](docs/assets/tui-run.svg)

## Start

Start with a short sample that you can share. The app sends text to OpenRouter for the judge and to the providers for your writers. It also saves the input in a run folder on your computer. Providers can charge for a run. The app shows the cost it records. Press **s** to stop after the current round.

- [Quick start for the app](docs/quick-start/app.md) shows how to install it, set your OpenRouter key, and run your first text.
- [Quick start for the command line](docs/quick-start/cli.md) shows how to edit a file with a spending target.
- [Learn](docs/learn/why.md) teaches the concepts in order: writers and the judge, parameters and floors, units, tries, the search, acceptance.
- [Guides](docs/guides/academic-paper.md) each do one task, such as [checking an edit offline](docs/guides/check-an-edit-offline.md) or [finding out why a run did not pass](docs/guides/why-a-run-did-not-pass.md).
- [Reference](docs/reference/cli.md) covers every option, key, parameter, outcome, event, provider and file.

Read [Calibration](docs/learn/calibration.md) to see how the project tests the floors. For claims about the content itself, check the source facts separately.

## Install a command you can run anywhere

From the checkout on macOS or Linux, choose a new installation directory. The installer copies the source and creates a private environment with the locked runtime dependencies.

```sh
uv run --locked python tools/install.py "$HOME/.local/share/deslopify-me"
export PATH="$HOME/.local/share/deslopify-me/bin:$PATH"
deslop --help
```

Add the `export PATH` line to your shell profile to keep the commands available in new terminals. The installed app works independently of the checkout and saves new runs under `runs/` in the directory where you launch it. Existing checkout commands, including `uv run deslop.py` and `watch.command`, still use the checkout's run folder.

| Checkout script | Installed command |
|---|---|
| `deslop.py` | `deslop` |
| `observe.py` | `deslop-observe` |
| `bench.py` | `deslop-bench` |
| `calibration.py` | `deslop-calibrate` |
| `make_battery.py` | `deslop-make-battery` |
| `corpus_floors.py` | `deslop-corpus-floors` |

## Develop

```sh
uv run --locked ruff check .
uv run --locked ruff format --check .
uv run --locked ty check                         # evaluation, provider, path and install code
uv run --locked python tools/check_install.py    # verify a fresh install outside the checkout
uv run --locked pytest -q --cov                  # branch coverage report
uv run --locked pytest -q                        # offline tests, with fake judges and writers
uv run python docs/build.py check                # the docs checks: examples, coverage, cross-links, links, redirects
uv run python docs/build.py build                # the site, into _site/
uv run python docs/screenshots.py                # regenerate the TUI screenshots in docs/assets
```

The docs site is built from `docs/` and deployed to GitHub Pages from `main` by `.github/workflows/pages.yml`. The docs checks run in CI with the tests. After adding or renaming a page or heading, run `uv run python docs/build.py urls --write`; a URL that leaves the site needs a line in `docs/redirects.txt`. [docs/notes/](docs/notes/README.md) keeps the design notes and history behind the current behaviour.

With an approved API budget, `uv run --locked python tools/live/live_academic.py runs/academic-probe` runs the opt-in live probes on synthetic passages. They cost money and retain raw answers.

## Code map

| Location | Responsibility |
|---|---|
| [src/](src/) | CLI and tool entry points, run settings and state, search engine, providers and reporting |
| [src/ui/](src/ui/) | Textual setup, dashboard, help and run watcher |
| [src/policy/](src/policy/) | Versioned battery and floors, evaluation, preservation and text units |
| [src/benchmarks/](src/benchmarks/) | Benchmark CLI, corpus and shared lab helpers |
| [src/calibration_tools/](src/calibration_tools/) | Calibration, policy generation and corpus-derived floors |
| [tools/](tools/) | Source installation, installation checks, live probes and exploratory experiments |
| [tests/](tests/) | Offline tests grouped by CLI, UI, runtime, policy, calibration and docs, with shared fakes and fixtures |
| [data/provenance/](data/provenance/) | Dataset metadata for locally downloaded corpora |

The five [reference projects](reference-projects/README.md) are independent research clones.
