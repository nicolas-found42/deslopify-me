# Editing API

Deslop Studio starts a local HTTP service and uses it for every editing run. The standalone `deslop-api` executable exposes the same service for local programs. It listens only on IPv4 loopback. See [start the API](../quick-start/api.md).

Every request requires `Authorization: Bearer <token>`. Use `Content-Type: application/json` for JSON request bodies. The maximum request body is 16 MiB. Responses use JSON except for the streamed event ledger.

## Start a run

`POST /v1/runs` accepts the source text and an optional team. The service uses the academic profile for every run.

```json
{"text":"The study enrolled 42 participants."}
```

When `team` is omitted, the API loads the saved team. To specify a different team for this run, send `team` as an array and optionally send `backup` as one writer object. Each writer object provides `provider`, `model`, optional `price_in` and `price_out` in dollars per million tokens, and `unmetered`. Both prices set to zero mean free. Setting `unmetered` to true omits the writer from cost estimates. [Writer team and prices](../learn/writer-team.md#prices)

A successful request returns HTTP 201 with a run ID in `id`. An invalid draft or team returns HTTP 422. A run can incur provider charges.

Studio starts a run with `PUT /v1/runs/{request_id}`, using a client-generated UUID. Repeating the same request ID and body in the same service session returns the original run ID. Reusing the request ID with a different body returns HTTP 409. The request ID is distinct from the returned run ID.

## Read progress and the result

- `GET /v1/runs/{id}` returns `running`, `run_folder`, and a typed progress `snapshot`. The snapshot includes the current stage and outcome, text, unit and check scores, costs, and attempts from the current and immediately preceding rounds. Its size does not grow with completed rounds. `snapshot.accepted_attempts` reports the cumulative improvement count and the accepted round and candidate IDs for the two most recent rounds. The policy checks are in `snapshot.checks`.
- `GET /v1/runs/{id}/result` returns `text` and `error` after the work ends. Read the snapshot's `outcome_code` and `success` to see whether the text passed. The result contains the best text available when work stops. The endpoint returns HTTP 409 while the run is active.
- `GET /v1/runs/{id}/events` streams the [event ledger](run-folder.md#events.jsonl) through the last record present when the request starts. The response uses `application/x-ndjson`. It includes earlier rounds and their recorded diagnostics. It returns HTTP 404 if the run ID is unknown or the ledger has yet to be created. The run folder keeps the ledger and other [run records](run-folder.md) after the service releases the run.

## Stop or release a run

`POST /v1/runs/{id}/stop` accepts `{"mode":"after_round"}` to finish the current round or `{"mode":"now"}` to stop immediately. HTTP 202 acknowledges the request. Poll the run until `running` is false to confirm completion.

`DELETE /v1/runs/{id}` releases a finished run from the service after you have read its result. HTTP 204 confirms release. The run folder remains available on disk. Active runs return HTTP 409. Requests for unknown run IDs return HTTP 404.

## Configure and test helpers

- `GET /v1/providers` lists each provider's `id`, a `connection` label, and any configuration `problem` detected by the service. It checks for configuration such as a key or executable.
- `GET /v1/providers/{provider}/models` lists models using the service's provider configuration. Set `refresh=true` to refresh the provider's catalog.
- `GET /v1/providers/{provider}/reasoning?model={model}` returns the model metadata, including known reasoning options, or JSON `null` if the service finds no match.
- `POST /v1/helpers/test` accepts a writer object and asks that helper to edit one short sample. It returns `status` of `passed`, `failed`, or `skipped`. The provider can charge for a test. The test creates no run folder.

## Check an edit

`POST /v1/checks` accepts `original` and `candidate` strings. It runs the exact preservation checks locally. The report returns `deterministic_checks_passed`, `semantic_review_required`, and any `problems`. [Check an edit offline](../guides/check-an-edit-offline.md)

## Service health

`GET /v1/health` returns `{"status":"ok"}` when the API is ready.
