# Editing API

Deslop Studio starts a local HTTP service and uses it for every editing run. The standalone `deslop-api` executable exposes the same service for local programs. It listens only on IPv4 loopback. See [start the API](../quick-start/api.md).

Every request requires `Authorization: Bearer <token>`. Requests and responses with bodies use JSON. Use `Content-Type: application/json` on POST requests. The maximum request body is 16 MiB.

## Start a run

`POST /v1/runs` accepts the source text and an optional team. The service uses the academic profile for every run.

```json
{"text":"The study enrolled 42 participants."}
```

When `team` is omitted, the API loads the saved team. To specify a different team for this run, send `team` as an array and optionally send `backup` as one writer object. Each writer object provides `provider`, `model`, optional `price_in` and `price_out` in dollars per million tokens, and `unmetered`. Both prices set to zero mean free. Setting `unmetered` to true omits the writer from cost estimates. [Writer team and prices](../learn/writer-team.md#prices)

A successful request returns HTTP 201 with a run ID in `id`. An invalid draft or team returns HTTP 422. A run can incur provider charges.

## Read progress and the result

- `GET /v1/runs/{id}` returns `running`, a `snapshot` with the stage, attempts, checks and costs, and `run_folder`. The folder includes the [run records](run-folder.md).
- `GET /v1/runs/{id}/result` returns `text` and `error` after the work ends. Read the snapshot's `outcome_code` and `success` to see whether the text passed. The result contains the best text available when work stops. The endpoint returns HTTP 409 while the run is active.

## Stop or release a run

`POST /v1/runs/{id}/stop` accepts `{"mode":"after_round"}` to finish the current round or `{"mode":"now"}` to stop immediately. HTTP 202 acknowledges the request. Poll the run until `running` is false to confirm completion.

`DELETE /v1/runs/{id}` releases a finished run from the service after you have read its result. HTTP 204 confirms release. The run folder remains available on disk. Active runs return HTTP 409. Requests for unknown run IDs return HTTP 404.

## Check an edit

`POST /v1/checks` accepts `original` and `candidate` strings. It runs the exact preservation checks locally. The report returns `deterministic_checks_passed`, `semantic_review_required`, and any `problems`. [Check an edit offline](../guides/check-an-edit-offline.md)

## Service health

`GET /v1/health` returns `{"status":"ok"}` when the API is ready.
