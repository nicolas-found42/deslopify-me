# Building the battery

The earlier research compared alternative phrasings by how well they separated plain passages from passages with a known pattern added. A separate meaning experiment compared accepted edits with deliberate changes to claims. [Historical benchmarks](../historical-benchmarks.md) preserves the datasets and measured results described at the time. The historical source is in [revision 4eadaaf](https://github.com/nicolas-found42/deslopify-me/tree/4eadaaf14c738fbc762b5de244287361251e90a7).

The current builder combines the [bundled questions](../../../rust/battery/bundled.json) with [reviewed corpus floors](../../../rust/battery/proxy_floors.json). Floors apply only to matching parameter definitions. [Calibration](../calibration.md) explains which reports can replace provisional floors. Use [`deslop-make-battery`](../../reference/tools.md#deslop-make-battery) to build the battery.
