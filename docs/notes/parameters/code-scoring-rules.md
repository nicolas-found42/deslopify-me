# Scoring rules

## Battery

The [battery module](../../../rust/battery.rs) parses and validates parameters, verifies identifiers and floors, and computes the manifest and rubric hashes. The [bundled battery](../../../rust/battery/bundled.json) contains the questions and defaults. [Evaluation](../../../rust/battery/evaluation.rs) converts typed judge replies to bounded scores and checks the result against the mandatory floors.

## Computed rules

[Deterministic checks](../../../rust/spec.rs) normalize text and score defined patterns without a provider request. The [parameter reference](../../reference/parameters.md) gives the active rule thresholds.

## Preservation

[Preservation checks](../../../rust/preservation.rs) locate protected spans and build the semantic audit questions that bind a candidate to its source. See [acceptance](../../learn/acceptance.md) for how these checks affect the outcome.

## Units

[Segmentation](../../../rust/units.rs) divides longer text around paragraph boundaries and reassembles the result. [Units](../../learn/units.md) explains what the search sees.

The [historical scoring source](https://github.com/nicolas-found42/deslopify-me/tree/4eadaaf14c738fbc762b5de244287361251e90a7) documents the older rubric behind the examples in this folder.
