# The search

## The problem

One edit rarely fixes everything. An edit that fixes [`stock`](../reference/parameters.md#stock) may break [`plain`](../reference/parameters.md#plain). A judge's single reading near a floor can fall either side of it. The search must keep improving without trusting one noisy reading.

## Rounds

A **round** is one batch of [tries](tries.md). Units search in parallel, and a unit that passes stops while the others keep going. Each unit still searching gets [`--k`](../reference/cli.md#--k) tries per round, 12 by default, spread over the writers. Tries of a round run in parallel.

## The best text and the archive

Each unit keeps its **best text**: the one with the fewest failing parameters, then the smallest shortfall below the floors, then the fewest parameters close to their floors, then the smallest edit. A text that failed the meaning audit is never a best text.

Each unit also keeps an **archive** of its five best texts. From the third round on, tries start from archive texts as well as the best one, so the search does not chase one line of edits.

## Patience

**Patience** is how many rounds a unit keeps going without a new best text. After [`--patience`](../reference/cli.md#--patience) rounds, 6 by default, the unit stops. [App runs](limits.md#app-runs-have-no-limits) have no patience. A round in which the writers were mostly rate-limited does not use up patience.

## Near-floor re-checks

A reading within 0.05 of its floor, on either side, is not trusted alone. A Score answer with confidence below 0.5 is not trusted either. deslopify-me asks again, with the questions in a new order:

- two readings on the same side of the floor settle at the lower one;
- a split gets a third reading, and the median of the three decides.

During the search, a try is re-checked only when every one of its failures is that close, so one noisy reading cannot block an otherwise passing try.

A unit that passes with a parameter close to its floor keeps searching for margin for up to two more rounds.

::: aside A re-check is not a second judge
Asking again in a new order measures stability. It is the same judge, so the readings are not independent votes. A reading is never retried until it comes out favorable.
:::

## Escalation

A unit that has gone two rounds without a new best can send its one-sentence edits to a stronger writer. Name it with [`--escalate`](../reference/cli.md#--escalate), or in the app with **Choose…** beside **escalate to**, under the writer team, which opens the model picker.

The stronger writer sees only the flagged sentences, so it costs little. It is not in the normal rotation, so it never writes a whole-text try. Without one, the unit keeps its team.

The stronger writer needs a known price like any writer. In the app, a model with no listed price asks for one when you choose it. A model that reasons before answering can run out of tokens on a one-sentence edit, so prefer one that answers directly.

## Polish

A unit that passes stops. [`--polish`](../reference/cli.md#--polish) keeps it searching for this many rounds without a new best. It is 0 by default, so acceptable wording is not rewritten.

Next: [acceptance](acceptance.md), what a passing search still has to prove.
