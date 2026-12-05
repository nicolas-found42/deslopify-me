# Check an edit offline

Compare an edit with its original using the editing API. The service runs the [content gates](../learn/tries.md#the-content-gates) locally, without contacting model providers. Set up the [loopback service](../quick-start/api.md) before sending a request.

## Run the check

Send the full text of each document to [`POST /v1/checks`](../reference/api.md#check-an-edit).

```json
{"original":"The study enrolled 42 students.","candidate":"The study enrolled 43 students."}
```

## Read the result

Read `deterministic_checks_passed` and the `problems` array. For example, changing 42 to 43 fails the exact quantity check. `semantic_review_required` is true when the texts differ. The content gates check exact preservation rules. Review the meaning separately or run the document through Studio.
