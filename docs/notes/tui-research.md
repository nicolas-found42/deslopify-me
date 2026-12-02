# Run-screen immersion: TUI library research

Question: what does the run screen need so a user can feel what each writer is doing and see what is changing in the whole text and in its parts, and which libraries help? Checked 2026-12-01 against the installed rich 15.0.0 and textual 8.2.8 (`.venv/lib/python3.14/site-packages`).

## Decision

Add no dependency. The dashboard stays one rich renderable (`tui.render`) drawn by a Textual widget that refreshes five times a second. Word diffs use stdlib `difflib`; streaming goes through a shared buffer that the refresh reads; fades are computed from timestamps inside the render.

## Observed (installed source and local runs)

- **Word diff.** `difflib.SequenceMatcher(None, a, b, autojunk=False)` over `re.findall(r"\s+|\S+", text)` tokens gives a clean word-level diff that keeps whitespace, and maps directly onto `rich.text.Text.append(..., style)`.
- **Streaming.** `ChatGenerator.rewrite` already streams (`engine.py`, `stream=True`) to measure time to first token. `App.call_from_thread` blocks the caller until the app thread runs it (`textual/app.py:1833-1836`), so calling it per token would stall writers; repeated `refresh()` calls coalesce into one repaint (`textual/widget.py:4324`). A lock-protected buffer read by the existing 0.2 s refresh costs nothing extra per token.
- **Time-driven animation.** Textual's own `LoadingIndicator` computes its frame from elapsed time inside `render()` (`textual/widgets/_loading_indicator.py:67-92`). `rich.color.blend_rgb` (`rich/color.py:580`) blends two colours by a factor, which is enough to fade a highlight by age. `TEXTUAL_ANIMATIONS` (`textual/constants.py:104`) lets a user turn animation off; the dashboard honours `none`.
- **Cost.** Rebuilding a 2,000-word `Text` with one style per word and rendering it at width 60 took about 2.3 ms per frame on one machine (synthetic text), so several lanes at 5 Hz are cheap.
- **Headless checks.** `App.run_test(size=...)` and `App.export_screenshot()` (`textual/app.py:2133`, `:1855`) are already used by `tests/test_app.py`; `rich.console.Console(record=True).export_svg()` renders `tui.render` directly for visual review.

## Considered and not adopted

- **redlines 0.6.2** (MIT) renders rich `Text`, but its core is the same `difflib.SequenceMatcher` call ([redlines.py#L265](https://github.com/houfu/redlines/blob/e3b8e01795553ba47c80b2accba7835a3a1cd45e/redlines/redlines.py#L265)) and it pulls in `click`, `rich-click` and `click-default-group`.
- **diff-match-patch** works on characters, not words; the upstream repository is archived.
- **ydiff** and **delta** are external pagers for unified diffs and cannot be embedded.
- **textual-plotext 1.0.1** was last released 2024-11-30, pins `plotext<6`, and has open import bugs (Textualize/textual-plotext #12, #15).
- **`Markdown.get_stream`** (`textual/widgets/_markdown.py:1155`) streams Markdown well but needs one widget per writer and an async producer on the app loop; it does not fit a single-renderable dashboard.
- **`textual.widgets.Sparkline`** (`textual/widgets/_sparkline.py`) is a widget, not a renderable; the dashboard draws its own one-line sparklines with the same block characters.

## Patterns borrowed (ideas only)

- [toad](https://github.com/batrachianai/toad) (AGPL-3.0; ideas only, no code): one screen showing every agent's state, diffs, streaming output.
- Per-agent activity lanes with a live output tail, as in k9s/btop-style dashboards: one row per worker, its stage, and the newest output.

## Limits

The fade timings and colours are judgement calls checked by eye on SVG renders, not user-tested. Live provider streaming was exercised with a fake stream only.
