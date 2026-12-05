# Use writers from several providers

A writer team can contain models from different providers. Each provider reads its key from the service environment. See the [provider list](../reference/providers.md).

## List the writers

In Studio, open **Your helpers** and choose **Add a helper**. Switch between providers to choose models from each. An integration can pass a [team array](../reference/api.md#start-a-run) with the provider and model IDs for each writer.

## Give more tries to one writer

The API runs one try per slot in the supplied team. Repeat a writer object if you want more tries from that writer in each round.

## Price a model with no known price

In Studio, choose **Change** next to the helper's price. API callers can set `price_in` and `price_out` in dollars per million tokens. See [prices](../learn/writer-team.md#prices).

## Test the team before a run

Choose **Test my helpers** to check that each distinct model responds. Then start the run from Studio when **Ready to start?** lists all required items as ready.
