# PROTOTYPE: deslop as a native desktop app (throwaway)

**Question:** what should a native Rust desktop deslop look like?
Three very different shells of the whole app on one window (egui 0.38). Each includes
setup, draft editor, writer team (effort, price, test, remove), fallback writer, profile,
model picker, actions palette, help, run view with three text views, units, 31 parameters,
writers at work, try funnel, log, stop controls, and the run result (copy, save, reuse, back).

```sh
cargo run --manifest-path prototype-desktop/Cargo.toml -- --variant A   # or B, C
```

Switch variants with the pink bar at the bottom or the ← / → keys.

| Round | A | B | C |
|---|---|---|---|
| 1 | Control Room: docked pro tool with team inspector, 31 floor gauges, writers/funnel/log dock | Manuscript: paper page with margin notes and tracked changes | Lineage: the run as a family tree on a pannable canvas |
| 2 | Control Room (kept) | Simple Steps: few words, one action per screen, for beginners | Guided Studio: five-step journey with an Explain panel, attempt pipeline and live story |

**Outcome:** C (Guided Studio) was chosen and built in full on the real engine as the
`deslop` desktop app in `rust/desktop/`. This folder is kept as a record of the rounds.

## What is fake

- The run is a timer in `src/state.rs` that walks hand-written edits through the real try stages.
  No provider or judge is called, no file is written, copy and save only show a notice.
- The units and their edits are fixed. Editing the draft does not change what the run edits.
- Parameters, floors, questions and fixes are the real 31 from `rust/battery/bundled.json`.

Screenshot mode: `--shot out.png --at 7 --run --speed 2.5 [--select 6]`. See `screenshots/`.
