# Quick start with the API

[Studio](app.md) starts its own local editing service when you open it. For another local program to call Deslop, start `deslop-api` with `DESLOP_API_TOKEN` set to a generated secret of at least 32 characters. The default address is `http://127.0.0.1:17341`. Set `DESLOP_API_PORT` to choose another port. Start the service in the folder where you want it to write run records.

You can point Studio at this service by setting `DESLOP_API_URL` and `DESLOP_API_TOKEN` before opening it. The service uses its own [provider keys](../reference/environment.md) for the model picker, helper tests, and editing runs.

1. Set up a [saved team in Studio](app.md#build-the-helper-team), or include a team in your request.
2. Send `POST /v1/runs` with your draft text. Keep the ID from the response.
3. Poll `GET /v1/runs/{id}` until `running` is false. Then read `GET /v1/runs/{id}/result`.

[Endpoint reference](../reference/api.md)
