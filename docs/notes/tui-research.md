# Run-screen immersion: TUI library research

These notes record what the run screen must make visible and what the earlier terminal layout experiments found. [Native dashboard](../../rust/ui/dashboard.rs)

## Long-text stress test and the Ghostty run screen

The current default shows changes since input. A writer's explanation is stored with each part's winning edit and appears immediately above its diff. The **v** key cycles through the latest edit and clean text. In Ghostty the interactive app enables color even when the parent process sets `NO_COLOR`. The captured native session inherited `NO_COLOR=1` alongside `TERM_PROGRAM=ghostty` and `COLORTERM=truecolor`. [Run-screen keys](../reference/keys.md#run-view)

At 209 × 45 cells the dashboard can keep its sections together by grouping tries with their exact IDs. The scorecard occupies the middle column. Outcomes stay below writer statistics at the foot of the right column as activity changes. On a replay reconstructed from a recorded three-part, 60-try round, all 31 parameter rows fit alongside the part diff and explanation, activity, writer statistics, outcomes, and recent log. The previous renderer had 267 rows of vertical scroll range in this replay. The revised renderer had zero. The full event log remains available in its section.

Three longer drafts tested the opening, ending, failing check and floor, meaning-check count, writer error, and review. Word wrapping determines how many rows each detail receives. When space runs short, the overview marks omitted prose with an ellipsis and keeps the ends of long diagnostics in view. The complete error and review remain in their respective detail sections. Unspaced wide-script text and long request identifiers were included.

| Selected draft | Error / review length in characters | All six details identifiable | All six wordings complete at every integer percentage through |
| --- | ---: | ---: | ---: |
| 422-word field report | 101 / 108 | 344 of 344 settings | 500% |
| 1,067-word incident report | 250 / 295 | 344 of 344 settings | 372% |
| 1,738-word multilingual report | 396 / 325 | 344 of 344 settings | 352% |

Each before-and-after pair used the same data, font size and initial scroll position. The 344 settings per draft cover 200–500% in one-percent increments and 28–70 pt in whole points. The first-screen check required a distinctive passage for each detail, including the cause of the error and the reviewer's requested correction. The complete-wording check required the full recorded error and review message and both complete boundary sentences. These measurements concern the tested records and terminal grids. [Layout regressions](../../rust/ui/dashboard.rs)

## High zoom follow-up, 200–500%

The compact overview now gives the selected draft's opening and ending their own labeled excerpts. A review message stays on screen when newer routine log events arrive. The meaning-check count uses the same calculation as the full outcomes panel. At 500%, the review finishes on row 10 of 13, leaving room for the writer and part counts and the keyboard controls. A particularly long ending shows its final words with an ellipsis. [Overview renderer](../../rust/ui/dashboard.rs) · [Regression tests](../../rust/ui/dashboard.rs)

The same two-part fixture was captured before and after at every integer percentage from 200 through 500 and every whole-point setting from 28 through 70, using the 14 pt reference. The 344 headless comparisons covered 103 distinct terminal grids. All six details fit in each revised initial viewport. Before this revision, five fit at 200% and three fit at 250%, 300%, 400%, and 500%. The checks found the full opening and closing sentences, named failing check with its score and floor, meaning-check stage, writer timeout, and full recent review message in the actual screen export. The font and window dimensions matched within each pair. Records with more text can require scrolling.

## Reading the current draft while monitoring a run

The December 2 follow-up asked which information deserves the first screen as the reader zooms. Four research assignments returned results covering prose and diffs, live monitors, Jev design experiments, and headless verification. None failed or remained open. The comparison below uses the earlier reflow implementation as its baseline.

### Design decisions

* **Give prose a readable column, then spend the remaining width on other work.** The dashboard opens on the current draft with a 78-cell line limit. Wider screens put scores and activity alongside it. In an experiment with human readers, Dyson and Kipping found that the longest lines tested could be read faster, while readers rated a medium line length easiest. W3C gives 80 glyphs as an optional visual-presentation target for blocks of text. The 78-cell limit is a design choice for this terminal. [Dyson and Kipping, Visible Language](https://journals.uc.edu/index.php/vl/article/view/5671) · [W3C Visual Presentation](https://www.w3.org/WAI/WCAG22/Understanding/visual-presentation.html#intent)
* **Let the reader choose when change markup appears.** Pressing **v** moves from the draft to changes since input, then to the latest winning edit. Underlines and strikethrough distinguish edits even when their colors look alike. Word's markup views and GitHub's unified and split diffs offer precedents for separate reading and comparison tasks. [Word markup views](https://support.microsoft.com/en-us/word/training/track-changes-in-word#select-the-markup-view) · [GitHub diff views](https://docs.github.com/en/pull-requests/how-tos/review-pull-requests/reviewing-proposed-changes-in-a-pull-request) · [W3C Use of Color](https://www.w3.org/WAI/WCAG22/Understanding/use-of-color.html)
* **Compress repeated states while retaining individual identities.** The overview groups waiting tries by exact IDs. It gives active tries and errors their own lines. Adjacent log records with matching messages and styles can share a line with the affected IDs. The full tables preserve individual records. Slurm uses array ranges for pending jobs, Grafana merges consecutive equal states on timelines, and htop supports following an individual process. [Slurm job arrays](https://slurm.schedmd.com/job_array.html#squeue) · [Grafana state timeline options](https://grafana.com/docs/grafana/latest/visualizations/panels-visualizations/visualizations/state-timeline/#state-timeline-options) · [htop manual](https://github.com/htop-dev/htop/blob/1d703553c51cbd704e9f3014de1849496b563617/htop.1.in)
* **Use scarce rows to answer questions.** A short overview pairs a named failing check with its score and minimum, the latest ended try with its outcome, and a draft excerpt with its part. Pending scores receive an explicit waiting state. The section menu opens the entire ledger. [Renderer](../../rust/ui/dashboard.rs) · [Navigation and view controls](../reference/keys.md#run-sections)

### Jev design experiments

Jev ranked six candidate ideas and answered 136 typed questions across eight invented layouts and six held-out examples. The model was `typesafe/jev-1.14-20261014` through OpenRouter. The experiments used invented text and records. The attachment, actual patch, and screenshots were reviewed locally. [TypeSafe decision responses](https://openrouter.ai/docs/guides/features/decisions#response-format)

In wide synthetic layouts, Jev assigned 0.93 probability to being able to identify the check and its floor alongside a prose column, compared with 0.67 for equal-width panels. The complete ledger scored 0.96 for recovering all individual scores. In the held-out compact layouts, explicitly labeling the floor scored 0.89, compared with 0.40 for punctuation alone. A forced-choice question also picked an archived check when the current run had no results. That error motivated a regression case distinguishing current state from old events. The probabilities describe model judgments on text fixtures. Human reading speed and preferences remain unmeasured.

### What fits before scrolling

The two-part fixture contains 40 tries, 31 parameter results, and five writers. Six questions test the draft opening, its complete final sentence, the named check with score and floor, the writer timeout, the meaning-check stage, and the full recent review event. Counts below come from the initial headless viewport. All coordinates include the app header.

| Zoom and grid | Earlier overview | Redesigned overview | What the reader gains |
| --- | ---: | ---: | --- |
| 100% · 294 × 67 | 5 of 6 | 6 of 6 | The complete draft ends on row 20, previously row 44. |
| 150% · 196 × 44 | 2 of 6 | 6 of 6 | The timeout and full review fit. The workload count moves from row 4 to row 15. |
| 200% · 147 × 33 | 1 of 6 | 5 of 6 | The final sentence fits on row 23. The full review is below the fold. |
| 500% · 58 × 13 | 0 of 6 | 3 of 6 | The opening, failing check with its minimum, and timeout fit together. |

All captures ran headlessly. The comparison covered 15 percentage sizes and all 255 whole-point Ghostty settings using the cell model documented below. Across 124 distinct grids, eight full detail views passed 992 width checks. Five interactive sizes down to 16 × 3 passed section navigation, scrolling, text-view cycling and try selection. At 16 × 3 only two content rows fit above the menu shortcut. Startup, completed, and multilingual runs were also captured at 147 × 33 and 58 × 13. Physical glyph rendering depends on the terminal, font, and display.

## Earlier run dashboard reflow, December 2, 2026

The reference run had room for more data than the dashboard displayed. A headless replay of revision `69be739` at 294 × 67 cells reproduced both symptoms with synthetic text. The diff asked the reader to enlarge the terminal, and the writer table replaced 21 of 40 tries with a count. Below the old 150 × 44 breakpoint the renderer omitted the funnel and writer statistics.

**Layout decisions.** Measure width in terminal cells, including double-width glyphs. Let text wrap and give each column its own vertical flow. At 236 available columns the text and log, tries, and scores and statistics can occupy three columns. Below 110 columns the panels stack. Long table records switch to labeled lines when their values exceed the available width. For multipart runs, measure the rendered panels and give spare rows to part previews. A short screen opens with live section totals. The section menu gives each panel the full reading width. The dashboard scrolls in one direction and retains the selected section through a resize. [Dashboard renderer](../../rust/ui/dashboard.rs) · [Scroll view and section menu](../../rust/ui.rs)

**Basis.** W3C reflow guidance describes preserving information and functionality as readers enlarge the display and scroll vertically. Terminal cells set the equivalent boundary for the dashboard. [W3C reflow guidance](https://www.w3.org/WAI/WCAG22/Understanding/reflow.html)

**Zoom coverage.** Ghostty 1.4.0 changes font size by one point with its standard zoom shortcuts and clamps sizes to 1–255 points. The capture uses 14 pt and 294 × 67 cells as the reference. For a font size of `p` points, the modeled grid is `floor(294 × 14 / p)` columns by `floor(67 × 14 / p)` rows. The 255 integer stops produce 117 distinct grids, from 4116 × 938 down to 16 × 3. Fifteen further comparison stops span 50% through 500%. Actual Ghostty cells depend on font metrics, display scaling, and pixel rounding. The captures exercise the original run screen with simulated dimensions and a fixed synthetic workload. [Ghostty font-size implementation](https://github.com/ghostty-org/ghostty/blob/v1.4.0/src/Surface.zig#L4813-L4858) · [Ghostty font configuration](https://ghostty.org/docs/config/reference#font-size)

**Observed results.** At the reference size, the full selected diff, 40 tries, 31 individual scores, two part cards, all six funnel stages, five writer-stat rows, and 14 log entries fit together. At half zoom the cards also fit both complete part texts. At 58 × 13 the initial screen shows all eight section summaries. At 16 × 3 only two body rows fit above the menu key. Page Down, End, the menu, and full-width details let the reader reach content at those sizes. Across the combined 124 distinct native and percentage grids, all eight detail renderings fit within the available width. The cell audit checked the final diff text, the queue number, the last funnel stage, and both ends of the log. Regression tests cover the tail of a long diff, the final try, a part beyond nine, wrapped parameter labels, and resizing while reading. Physical font legibility at the extremes still depends on the display and the reader. [Regression cases](../../rust/ui/dashboard.rs) · [Run-screen controls](../reference/keys.md#run-sections)

Both research assignments completed. One checked the library documentation and responsive panel behavior. The other checked Ghostty zoom and the headless capture matrix.

## Rendering decisions

The native dashboard measures both glyph width and available rows. It retains whitespace in word diffs, makes each panel available at full width, and reads streamed writer output from shared state as the display refreshes. Updates driven by elapsed time can fade without blocking a writer. [Dashboard renderer](../../rust/ui/dashboard.rs) · [Terminal renderer](../../rust/ui/terminal.rs)

## Patterns considered

A single dashboard can show a row for each writer, their current stage, and a short tail of live output. This pattern has analogues in [Toad](https://github.com/batrachianai/toad) and process monitors. Character diffs and external pagers were evaluated against the need to preserve readable word boundaries inside the app.

## Limits

The capture sweep checked legibility at modeled terminal cell grids. Physical font legibility depends on the display and reader. The historical streaming checks used synthetic streams.
