# Jev in development reviews

The Studio follow-up review used We Build Databases’ [Jev, job by job](https://github.com/WeBuildDatabases/jev-job-by-job/tree/78738f4c79833fa3bb14fd673268af1fd9fac602/research/typesafe-pages) at revision `78738f4c79833fa3bb14fd673268af1fd9fac602`. The workflow uses the cookbooks and review tools outside the application. Use public excerpts and synthetic fixtures for hosted judgments.

## Replay the cookbook cases

In a scratch directory, clone the reference repository and check out the pinned revision. Use a Python environment with NumPy and Pillow.

```sh
git clone https://github.com/WeBuildDatabases/jev-job-by-job.git
cd jev-job-by-job
git checkout --detach 78738f4c79833fa3bb14fd673268af1fd9fac602
python3 -m venv .venv
. .venv/bin/activate
python -m pip install numpy Pillow
cd tests
JEV_JOBS_BUDGET_USD=0 python run_all.py J04 J05 J19
JEV_JOBS_BUDGET_USD=0 python run_stress.py S04 S05
git diff --exit-code -- results/cache.jsonl
```

Inspect the selected job rows in `results/RESULTS.md`. The runner records job exceptions in that file and may still exit successfully. The zero budget makes a cache miss fail before a provider request. J04 checks whether the cited passage supports the claim, including a code-only rejection of a fabricated quote. S05's cached result accepted a retired connector guide, so check source versions and dates even when the model is confident.

## Carry the methods into a Studio change

| Cookbook | Development check |
| --- | --- |
| [Guardrails](https://github.com/WeBuildDatabases/jev-job-by-job/blob/78738f4c79833fa3bb14fd673268af1fd9fac602/research/typesafe-pages/llm_guardrails.md) | Screen fetched references with `jev_screen`. Review flagged text as reference material. The review paused on instructional examples before using the surrounding technical evidence. |
| [Line-by-line search](https://github.com/WeBuildDatabases/jev-job-by-job/blob/78738f4c79833fa3bb14fd673268af1fd9fac602/research/typesafe-pages/semantic_find.md) | Give `jev_find` path-labeled candidate passages and check whether it found an answer before using the ranking. With the keyboard reference present, it found Studio’s active-step promise. With that sentence removed, it reported the answer absent while still ranking a candidate first. |
| [Citation checks](https://github.com/WeBuildDatabases/jev-job-by-job/blob/78738f4c79833fa3bb14fd673268af1fd9fac602/research/typesafe-pages/citation_check.md) and [parallel questions](https://github.com/WeBuildDatabases/jev-job-by-job/blob/78738f4c79833fa3bb14fd673268af1fd9fac602/research/typesafe-pages/parallel_questions.md) | Run the actual probes and give `jev_verify` separate claims for focus, displayed stage, and result availability. Cite the exact contract and log for each claim. Remove the relevant log in a control to make sure a passing summary alone cannot establish the behavior. |
| [Coding agents](https://github.com/WeBuildDatabases/jev-job-by-job/blob/78738f4c79833fa3bb14fd673268af1fd9fac602/research/typesafe-pages/coding-agents.md) | Use `jev_gate` to check a bounded diff against the request and test evidence. Resolve uncertain judgments against the owning source and tests, then rerun the checks after edits. |

Run these local probes from the Deslop checkout before judging changes to these contracts.

```sh
cargo test --locked --lib desktop::accessibility_tests
cargo test --locked --lib active_run_can_only_be_released_after_its_stop_is_observed
cargo test --locked --test editing_api --test offline_commands
```

The Studio tests send synthetic events through the production egui frame. The tour regression keeps keyboard focus in the modal while a run completes, then checks for **Copy result** after dismissal. A second case keeps an explicitly selected step through the same transition. The run-folder test checks the exact file URL handed to the native integration. The API tests use loopback and include a stopped run whose files survive release.

Keep before and after results and cite the specific assertions you relied on. A fresh review should cover at least one adjacent case. Keep the full contributor checks from the [README](../../README.md#develop) as the baseline. Live writer quality, native file-manager behavior, and screen-reader behavior each require their own evidence.
