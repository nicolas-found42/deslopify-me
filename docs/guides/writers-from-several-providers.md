# Use writers from several providers

A writer team can contain models from different providers. The [provider list](../reference/providers.md) explains how to set up access for each provider.

## List the writers

In Studio, open **Your helpers** and choose **Add helpers**. Switch between providers to select models from each, then confirm your selection. An integration can pass a [team array](../reference/api.md#start-a-run) with the provider and model IDs for each writer.

## Give more tries to one writer

The API runs one try per slot in the supplied team. Repeat a writer object if you want more tries from that writer in each round.

## Price a model with no known price

In Studio, choose **Enter price** on the helper's card. API callers can set `price_in` and `price_out` in dollars per million tokens. See [prices](../learn/writer-team.md#prices).

## Test the team before a run

Choose **Test my helpers** to check that each distinct model responds. Providers may charge for these requests. Testing is optional. Fix any issues listed under **Ready to start?**, then choose **Start**.
