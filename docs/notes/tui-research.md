# Run-screen immersion: TUI library research

These notes record what the run screen must make visible and what the earlier terminal layout experiments found. [Native dashboard](../../rust/ui/dashboard.rs)

## Writing desk and action search

A second review began from the working native editor, including its paper surface, responsive rail and synchronized renderer. Six research assignments returned evidence on dashboard hierarchy, color, keyboard navigation, motion, frame measurement and reading. The researchers used [Awesome TUIs](https://github.com/rothgar/awesome-tuis), [Awesome CLI Apps](https://github.com/agarrharr/awesome-cli-apps), [Awesome Ratatui](https://github.com/ratatui/awesome-ratatui) and [Awesome Terminal Aesthetics](https://github.com/kud/awesome-terminal-aesthetics) for discovery. The decisions below draw on the owning projects.

| Design question | What transferred to this editor |
| --- | --- |
| Which surface deserves the width? | bottom assigns different weights to the primary plot and its legend and lets users expand a pane. Glow gives prose a bounded reading width. F8 opens a centered manuscript with its own word count and logical cursor position. In the overview, the draft keeps its measure when more width becomes available. [bottom layouts](https://clementtsang.github.io/bottom/stable/configuration/config-file/layout/) · [Glow](https://github.com/charmbracelet/glow#word-wrapping) |
| How does a reader find a command? | Posting pairs searchable commands with shortcuts. GitUI separates availability from quick-bar priority. F2 searches the actions of the current screen. On a run it consumes the same action rows as the sections menu. A manually stopped run keeps accepting the graceful-stop key without escalating on a repeat. [Posting command palette](https://posting.sh/guide/command_palette/) · [GitUI command metadata](https://github.com/gitui-org/gitui/blob/d7214eccb3cac52ce3f8d9ca18f218671821eeee/src/components/command.rs#L38-L86) · [Kitty repeat events](https://sw.kovidgoyal.net/kitty/keyboard-protocol/#event-types) |
| What identifies focus across color profiles? | Helix gives selection, cursor and inactive chrome separate roles. Opaline demonstrates the same selected marker in light and dark themes. The editor resolves foreground and background together in limited palettes and retains the marker, word labels and diff attributes. [Helix theme roles](https://docs.helix-editor.com/themes.html) · [Opaline](https://github.com/hyperb1iss/opaline/tree/c9edc3df25396f0688e789c73e8ec3019fd52b5e) |
| How should an edit read? | Delta distinguishes the context around an edit from the exact changed spans. The result comparison now counts added and removed words. For spacing-only edits it gives spaces, tabs and line breaks visible symbols alongside the affected passage. The reader can still switch to the clean result. [Delta](https://dandavison.github.io/delta/) |
| Where does motion belong? | Exabind confines a keypress effect to the relevant keys. TachyonFX supports cell filters and elapsed-time effects, and animate provides clock-driven scalar tweens. Here the input and the dimmed workspace settle on the first paint. A short eased change in the overlay title supplies the entrance. The existing renderer can animate that small region directly. [Exabind key effects](https://github.com/junkdog/exabind/blob/781be738d166bfc1623306fd90b31b9f7be49160/core/src/fx/effect.rs#L143-L177) · [TachyonFX](https://github.com/ratatui/tachyonfx) · [animate](https://github.com/vyfor/animate) |
| How can the frame be checked? | Ghostty documents synchronized output and changed-cell updates. Termlens exposes completed-frame waits, and asciicast v3 represents resize events explicitly. The local PTY tests exercise the binary and inspect the resulting VT screen. The watcher now reads physical dimensions before interpreting pointer and page navigation. [Ghostty synchronized output](https://ghostty.org/docs/help/synchronized-output#for-developers) · [Termlens](https://github.com/vyncint/termlens#waiting-without-sleeps) · [asciicast v3](https://docs.asciinema.org/manual/asciicast/v3/#r---resize) |

The baseline 120 × 40 help transition sent 61,353 bytes of truecolor frame payload across six draws. In a repeated same-size capture the revised transition sent 14,618 bytes across five draws. Four cells changed on each secondary frame. In a matched 108 × 31 focus capture, the selected team label measured 3.21:1 on the nominal standard palette. On the revised build it measured 7.33:1. Windows-profile paper metadata rose from 2.83:1 to 17.47:1. These ratios describe the sampled, decoded colors. A user's terminal theme can change the actual indexed colors.

At 108 × 14 a scrolled test document opened on paragraph six. Shrinking the baseline to 44 × 14 moved the first visible heading to paragraph four. The new renderer associates displayed prose rows with passage offsets. The same test kept paragraph six visible through 44 × 14, 34 × 14, and the return to 108 × 14. The regression also widens the scorecard across its previous 335-column cutoff. [Dashboard regressions](../../rust/ui/dashboard.rs) · [Terminal palette and damage regressions](../../rust/ui/terminal.rs) · [Interactive editor checks](../../tests/terminal_ui.rs) · [Watcher resize checks](../../tests/watch_terminal.rs)

## Native TUI craft review, December 2026

At 108 × 31 the original setup devoted three full rows to a blue Start button. The draft had a bright outline, its own scroll track and a separate word count. The available width still clipped the writer picker's price heading, while the setup offered no visible help shortcut. Before the redesign, ordinary body text measured 14.19:1 against its background. The selected table label measured 3.78:1 and the scroll thumb 1.55:1 against its track. Those ratios use sRGB relative luminance for the specified truecolors. Terminal users can redefine their indexed colors.

### Reference applications

Two research assignments returned primary-source evidence, one on reference applications and one on rendering and animation. The discovery lists were [Awesome TUIs](https://github.com/rothgar/awesome-tuis), [pythops’ Awesome TUIs](https://github.com/pythops/awesome-tuis) and [Awesome Ratatui](https://github.com/ratatui/awesome-ratatui). The reference apps were inspected through first-party screenshots, documentation, source and recorded demos.

| Reference | Design decision |
| --- | --- |
| Frogmouth gives prose its own reading surface and reserves the border cells before a pane gains focus. | Keep the writing column steady when moving focus. Give the active pane and the selected row distinct treatments. [Frogmouth screen implementation](https://github.com/Textualize/frogmouth/blob/15c3e85a6e84b2e4a6845723acf12beb54c81eb2/frogmouth/screens/main.py#L40-L89) |
| Lazygit defines separate theme roles for active borders, selection and selection in an inactive view. Its keys include a bindings menu and a pane expansion command. | Use a small set of contextual keys in the footer and offer a full-width reading view reachable from the keyboard. [Lazygit theme roles](https://github.com/jesseduffield/lazygit/blob/dcafa66bef5e35e21c92a984364e50b859038f3d/docs/Config.md#L169-L207) · [Keybindings](https://github.com/jesseduffield/lazygit/blob/dcafa66bef5e35e21c92a984364e50b859038f3d/docs/keybindings/Keybindings_en.md#L23-L29) |
| bottom’s demo lets its monitors settle, expands a panel, changes focus and returns to the overview. | Test a sequence with the same data and geometry on both builds. A single screenshot cannot show a displaced selection or an unnecessary repaint. [bottom’s VHS recording script](https://github.com/ClementTsang/bottom/blob/8ebc8521b03a554d04a7360548320f9e71f40d07/demos/demo.tape#L30-L79) |
| Micro ships themes for basic, indexed and truecolor terminals. Helix names semantic roles such as inactive statuslines and focused selections. | Keep text labels and attributes meaningful when the palette collapses to fewer colors. [Micro features](https://github.com/micro-editor/micro#features) · [Helix themes](https://docs.helix-editor.com/themes.html#color-palettes) |

### Rendering and motion tools

Ratatui composes a logical frame and compares it with its predecessor before sending cells to the terminal. Its implementation handles wide glyphs and their continuation cells. The native editor follows that model with its existing frame type. One final damage calculation covers setup, popups and the dashboard. The virtual-terminal tests reconstruct the displayed cells after each write. [Ratatui rendering](https://ratatui.rs/concepts/rendering/under-the-hood/) · [Wide-cell diff](https://github.com/ratatui/ratatui/blob/9ecdde77b658b899a447c076c264f9011df2d8a6/ratatui-core/src/buffer/diff.rs#L163-L179)

TachyonFX demonstrates elapsed-time effects applied after widget rendering, including selection of the cells an effect may change. This first redesign eased the backdrop while the dialog accepted input. The later writing-desk review moved that transition to the heading. Synchronized output groups the resulting writes into a frame on supporting terminals. The renderer ends each batch before waiting for more input, and absolute cursor addressing also works when an emulator ignores synchronized output. [TachyonFX effect composition](https://github.com/ratatui/tachyonfx/blob/dac4d287f4593174c9b2d13f18d582c03cbb9e8b/README.md#L112-L145) · [Synchronized-output specification](https://github.com/contour-terminal/contour/blob/master/docs/vt-extensions/synchronized-output.md#semantics)

### What changed in the native app

The first redesign kept an outlined editor above a team disclosure and rectangular Start button. At 108 × 31 it still looked like the original form. The second design gives the draft and the run controls different jobs on screen. A line-numbered paper surface holds the draft. Its dark side column holds writer readiness and a fixed Start action. At smaller sizes the controls stack. During a run, each mark on the score strip represents a mandatory parameter. The returned document can be compared against the complete input. The same paper surface carries a selected model’s profile and the wide watcher's draft preview.

| Tested interaction | Original | Redesigned |
| --- | --- | --- |
| Settled result at 108 × 31 for 1.2 seconds | 51,600 terminal bytes | 0 bytes |
| Same result after shrinking to 44 × 12 for 1.2 seconds | 20,190 bytes | 0 bytes |
| Same result after returning to 108 × 31 for 1.2 seconds | 51,600 bytes | 0 bytes |
| Watcher with inherited 84 × 20 dimensions, resized to 34 × 7 | Still addressed row 20 | Addressed rows 1–7 |
| Moving focus to the team action | A color change at the end of the keypress | Selection appears immediately; a 30-cell rule was sampled at 0, 15, 24, 28 and 30 cells over 123 ms. Reduced motion showed all 30 on the first sample. |

The result checks used pseudo-terminals, the same synthetic draft and loopback providers. The run reached final document verification in both builds. The byte counts describe those settled intervals. The focus timing describes one capture. Real terminals may refresh at a different cadence. Regression tests cover wide-glyph replacement, resizing before keyboard dispatch, and physical terminal flags at exit. [Editor PTY tests](../../tests/terminal_ui.rs) · [Watcher PTY tests](../../tests/watch_terminal.rs) · [Frame renderer and palette tests](../../rust/ui/terminal.rs)

The sections below preserve earlier experiments and their historical measurements.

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
