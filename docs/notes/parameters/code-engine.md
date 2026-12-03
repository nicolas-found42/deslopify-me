# Search engine

The [search implementation](../../../rust/engine/search.rs) scores candidates, audits preservation, rechecks uncertain readings, and evaluates the assembled document. [Prompt construction](../../../rust/engine/search/prompts.rs) tells writers which constraints and weak parameters apply to their current passage. The [judge adapter](../../../rust/providers/scorer.rs) builds typed questions and handles the response records. The [report writer](../../../rust/engine/report.rs) records the result.

See [the stages of a try](../../learn/tries.md), [search](../../learn/search.md), and [acceptance](../../learn/acceptance.md) for the decisions implemented in these modules.

An earlier implementation is preserved in [revision 4eadaaf](https://github.com/nicolas-found42/deslopify-me/tree/4eadaaf14c738fbc762b5de244287361251e90a7).
