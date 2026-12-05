# Studio accessibility audit

The shipped Studio is a native egui/eframe application. A narrow viewport exercises split-screen and magnification behavior on desktop. The checkout also contains a historical desktop prototype and a documentation site.

## Criteria used

| Area | Checks and sources |
|---|---|
| Keyboard and focus | Traverse by Tab and Shift+Tab, activate the intended control, keep focus visible in scrolling regions, and restore focus after dismissing a modal. Use these desktop criteria alongside Apple's guidance. [WCAG2ICT keyboard guidance](https://www.w3.org/TR/wcag2ict-22/#applying-sc-2-1-1-keyboard-to-non-web-documents-and-software) · [Apple keyboard guidance](https://developer.apple.com/design/human-interface-guidelines/keyboards) · [Apple focus guidance](https://developer.apple.com/design/human-interface-guidelines/focus-and-selection) · [WAI modal pattern](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/) |
| Layout | Test the desktop layout, sidebar and journey breakpoints, short windows, and 320- and 390-point widths. Use 200% enlargement and the web reflow reference as stress cases. [Apple accessibility guidance](https://developer.apple.com/design/human-interface-guidelines/accessibility) · [Apple window guidance](https://developer.apple.com/design/human-interface-guidelines/windows) · [W3C Reflow](https://www.w3.org/WAI/WCAG22/Understanding/reflow.html) |
| Names, roles, and feedback | Check names on fields and repeated actions, state on selection controls, and explicit waiting, failure, and completion text. Inspect live semantics through AccessKit. [W3C Name, Role, Value](https://www.w3.org/WAI/WCAG22/Understanding/name-role-value.html) · [W3C Status Messages](https://www.w3.org/WAI/WCAG22/Understanding/status-messages.html) · [egui 0.38 accessibility guidance](https://raw.githubusercontent.com/emilk/egui/0.38.0/docs/accessibility.md) |
| Contrast and hit areas | Verify ordinary foreground/background text pairs at 4.5 to 1. Check relevant focus and control edges against adjacent colors and use an approximately 24-point minimum hit area as a desktop design target. [W3C text contrast](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) · [W3C non-text contrast](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html) · [W3C Target Size](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html) |

## Compact workspace and appearance

In short windows and at high zoom, the journey and Actions share one row. Use Actions to reopen the tour, explain the current step, or open Live story. The Helpers step shows run readiness before the glossary and explanation. The result step puts the verdict, copy, and save controls at the top.

Studio follows the window’s system appearance while it is open. The manuscript, status, focus, and difference-mark colors have contrast checks in both appearances.

## Evidence boundary

The tests run the production Studio frame with synthetic keyboard events, model catalogs, and run snapshots. They inspect AccessKit roles, names, focus, actions, and bounds. Offscreen renders use the pinned egui renderer and local synthetic content. The baseline reproduced an inverted-clamp panic on first launch at 320 points, clipped setup controls at narrow sizes, and command results that lost focus after Tab.

System screen readers, native file dialogs, real devices, and platform accessibility adapters need separate hands-on verification. eframe's web implementation discards AccessKit updates in this version, so the native tree would not establish browser accessibility for a future port. [eframe 0.38 web runner](https://raw.githubusercontent.com/emilk/egui/0.38.0/crates/eframe/src/web/app_runner.rs)
