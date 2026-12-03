import copy
import json
from dataclasses import asdict, replace
from pathlib import Path

import pytest

from calibration_tools import cli as calibration
from calibration_tools import make_battery
from policy import battery

FIXTURE = (
    Path(__file__).resolve().parents[1] / "fixtures" / "calibration-diagnostic.jsonl"
)


def manifest():
    return json.loads(battery.BATTERY_FILE.read_text())


def write_manifest(tmp_path, document):
    path = tmp_path / "battery.json"
    path.write_text(json.dumps(document))
    return path


def dataset():
    return calibration.load_dataset(FIXTURE, diagnostic=True)


def write_dataset(tmp_path, meta, rows, *, refreeze=False):
    if refreeze:
        meta["frozen_test_digest"] = calibration.frozen_digest(rows)
    path = tmp_path / "dataset.jsonl"
    path.write_text("\n".join(json.dumps(r) for r in [meta, *rows]) + "\n")
    return path


def policy():
    return {"max_false_accept": 0.05, "max_false_reject": 0.10, "confidence": 0.95}


def test_manifest_covers_every_requirement_with_explicit_provisional_floors():
    loaded = battery.load()
    assert {p.id for p in loaded} == battery.EXPECTED_IDS
    assert len(loaded) == len(battery.EXPECTED_IDS) == 31
    # Floors sit in TypeSafe's meaningful band: never stricter than P(defect) <= 0.30, never passing P(defect) >= 0.70.
    assert all(
        p.required and 0.30 <= p.threshold <= 0.70 and p.calibration_status == "pending"
        for p in loaded
    )
    assert all(
        p.floor_origin in ("provisional_policy", "semantic_audit_floor")
        or p.floor_origin.startswith("proxy_corpus:")
        for p in loaded
    )
    assert sum(p.kind == "hybrid" for p in loaded) == 15
    assert all(p.fix.strip() for p in loaded)
    assert {p.aggregate for p in loaded if p.kind == "hybrid"} == {
        "worst_occurrence",
        "document_rate",
    }
    assert battery.BY_ID["plain"].acceptable_levels == (1, 2)
    assert battery.BY_ID["voice"].required and battery.BY_ID["generic_content"].required
    assert battery.manifest_hash(loaded) == manifest()["meta"]["manifest_hash"]


def test_canonical_builder_matches_checked_in_manifest_and_has_no_screening_shortcut():
    built, _ = make_battery.build()
    assert [asdict(p) for p in built] == [asdict(p) for p in battery.load()]
    with pytest.raises(ValueError, match="legacy"):
        make_battery.build({"voice": {"auc": 0.1, "threshold": 0.1}})


@pytest.mark.parametrize(
    "mutation",
    [
        lambda d: d["parameters"].pop(),
        lambda d: d["parameters"].append(d["parameters"][0]),
        lambda d: d["parameters"][0].update(required=False),
        lambda d: d["parameters"][0].update(threshold=None),
        lambda d: d["parameters"][0].update(threshold=float("nan")),
        lambda d: d["parameters"][0].update(threshold=float("inf")),
        lambda d: d["parameters"][0].update(threshold=True),
        lambda d: d["parameters"][0].update(threshold=0),
        lambda d: d["parameters"][0].update(threshold=1.1),
        lambda d: d["parameters"][0].update(criteria={"true": "", "false": "bad"}),
        lambda d: d["parameters"][0].update(scope="advisory"),
        lambda d: d["parameters"][0].pop("floor_origin"),
        lambda d: d["parameters"][0].update(unknown_field="value"),
        lambda d: d["meta"].update(judge_model="typesafe/jev-latest"),
    ],
)
def test_broken_contract_cannot_load(tmp_path, mutation):
    document = manifest()
    mutation(document)
    with pytest.raises(ValueError):
        battery.load(write_manifest(tmp_path, document))


def test_manifest_edits_cannot_reuse_a_previous_hash(tmp_path):
    document = manifest()
    document["parameters"][0]["threshold"] = 0.9
    with pytest.raises(ValueError, match="hash"):
        battery.load(write_manifest(tmp_path, document))


def test_duplicate_json_keys_cannot_hide_a_rule_change(tmp_path):
    path = tmp_path / "duplicate.json"
    path.write_text('{"meta": {}, "meta": {}, "parameters": []}')
    with pytest.raises(ValueError, match="duplicate JSON"):
        battery.load(path)


def test_score_must_name_acceptable_and_unacceptable_levels():
    params = list(battery.BATTERY)
    index = next(i for i, p in enumerate(params) if p.id == "plain")
    for levels in ((), (True,), (1, 1), (3,), (0, 1, 2)):
        params[index] = replace(battery.BY_ID["plain"], acceptable_levels=levels)
        with pytest.raises(ValueError):
            battery.validate(params)


def test_hashes_distinguish_floor_policy_from_evaluator_definition():
    changed_floor = [replace(p, threshold=0.9) for p in battery.BATTERY]
    assert battery.manifest_hash(changed_floor) != battery.manifest_hash()
    assert battery.rubric_hash(changed_floor) == battery.rubric_hash()
    changed_rubric = [replace(p, q=p.q + " New instruction.") for p in battery.BATTERY]
    assert battery.rubric_hash(changed_rubric) != battery.rubric_hash()


@pytest.mark.parametrize(
    "field,value",
    [
        ("audience", "children"),
        ("unit_words", "500"),
        ("semantic_audit_version", "3.0"),
        ("semantic_floor", "0.9"),
        ("evaluator_adapter", "another_adapter"),
        ("evidence_origin", "another_origin"),
        ("sdk_version", "another_sdk"),
    ],
)
def test_provisional_floor_never_claims_calibration_and_context_changes_invalidate_it(
    field, value
):
    p = battery.BY_ID["voice"]
    assert battery.calibration_matches(p, {}) == (False, "pending")
    meta, _, _ = dataset()
    validated = replace(
        p,
        calibration_status="validated",
        floor_origin="calibration:example",
        calibration_context=meta["scorer"],
    )
    assert battery.calibration_matches(validated, meta["scorer"]) == (True, "validated")
    match, reason = battery.calibration_matches(
        validated, {**meta["scorer"], field: value}
    )
    assert not match and field in reason


def test_synthetic_fixture_never_masquerades_as_human_calibration():
    with pytest.raises(ValueError, match="synthetic"):
        calibration.load_dataset(FIXTURE)
    meta, rows, digest = dataset()
    report = calibration.run_calibration(meta, rows, digest, battery.BATTERY, policy())
    assert report["status"] == "diagnostic_only"
    assert set(report["thresholds"]) == battery.EXPECTED_IDS
    assert all(v["floor"] is None for v in report["selection"].values())
    with pytest.raises(ValueError, match="human-labeled"):
        make_battery.from_calibration(battery.BATTERY, report)


def test_label_provenance_cannot_be_claimed_by_changing_a_header(tmp_path):
    meta, rows, _ = dataset()
    meta["label_source"] = "human"
    with pytest.raises(ValueError, match="provenance"):
        calibration.load_dataset(write_dataset(tmp_path, meta, rows))


def test_family_variants_cannot_cross_split_boundaries(tmp_path):
    meta, rows, _ = dataset()
    rows[0]["split"] = "calibration"
    with pytest.raises(ValueError, match="family leakage"):
        calibration.load_dataset(write_dataset(tmp_path, meta, rows), diagnostic=True)


def test_duplicate_sources_cannot_evade_grouping_by_renaming_family(tmp_path):
    meta, rows, _ = dataset()
    rows[1]["family_id"] = "invented-family"
    with pytest.raises(ValueError, match="different document families"):
        calibration.load_dataset(write_dataset(tmp_path, meta, rows), diagnostic=True)


def test_candidate_reused_as_another_source_cannot_cross_families(tmp_path):
    meta, rows, _ = dataset()
    calibration_row = next(r for r in rows if r["split"] == "calibration")
    test_row = next(r for r in rows if r["split"] == "frozen_test")
    test_row["original"] = "  " + calibration_row["text"].replace(" ", "\n ") + "  "
    with pytest.raises(ValueError, match="different document families"):
        calibration.load_dataset(
            write_dataset(tmp_path, meta, rows, refreeze=True), diagnostic=True
        )


def test_frozen_test_change_is_detected(tmp_path):
    meta, rows, _ = dataset()
    test_row = next(r for r in rows if r["split"] == "frozen_test")
    test_row["text"] += " New text."
    test_row["word_count"] = len(test_row["text"].split())
    with pytest.raises(ValueError, match="frozen test"):
        calibration.load_dataset(write_dataset(tmp_path, meta, rows), diagnostic=True)


@pytest.mark.parametrize(
    "change",
    [
        {"model": "typesafe/jev-1.13"},
        {"rubric_hash": "stale"},
        {"prompt_version": "1.0"},
        {"normalizer_version": "1.0"},
        {"semantic_audit_version": "1.0"},
        {"semantic_floor": "0.90"},
    ],
)
def test_scorer_fingerprint_changes_require_new_calibration(tmp_path, change):
    meta, rows, _ = dataset()
    meta["scorer"].update(change)
    with pytest.raises(ValueError, match="production"):
        calibration.load_dataset(write_dataset(tmp_path, meta, rows), diagnostic=True)


def test_floors_cannot_be_selected_on_the_frozen_test():
    _, rows, _ = dataset()
    with pytest.raises(ValueError, match="calibration split"):
        calibration.choose_floor(rows, battery.BY_ID["plain"], policy())


def test_frozen_scores_do_not_influence_threshold_selection():
    meta, rows, digest = dataset()
    first = calibration.run_calibration(meta, rows, digest, battery.BATTERY, policy())
    changed = copy.deepcopy(rows)
    for row in changed:
        if row["split"] == "frozen_test":
            row["scores"] = {pid: 0.99 for pid in battery.EXPECTED_IDS}
    second = calibration.run_calibration(
        meta, changed, digest, battery.BATTERY, policy()
    )
    assert first["selection"] == second["selection"]
    assert first["thresholds"] == second["thresholds"]
    assert first["evaluations"]["frozen_test"] != second["evaluations"]["frozen_test"]


def test_family_statistics_do_not_count_correlated_variants_as_independent():
    _, rows, _ = dataset()
    one = copy.deepcopy(rows[0])
    repeated = [{**copy.deepcopy(one), "id": str(i)} for i in range(100)]
    result = calibration.classification_metrics(
        repeated, lambda _: True, lambda _: True
    )
    assert result["record_false_reject"]["count"] == 100
    assert result["family_false_reject"]["count"] == 1
    assert result["family_false_reject"]["upper_bound"] == pytest.approx(0.95)


def test_exact_upper_bound_makes_small_sample_uncertainty_visible():
    assert calibration.binomial_upper(0, 0) == 1
    assert calibration.binomial_upper(0, 1) == pytest.approx(0.95)
    assert calibration.binomial_upper(0, 299) == pytest.approx(0.0099691468)
    assert calibration.binomial_upper(1, 10) > calibration.binomial_upper(0, 10)
    assert calibration.binomial_upper(10, 10) == 1


def test_missing_score_is_nonapproval_and_conjunction_cannot_average_it_away():
    _, rows, _ = dataset()
    row = copy.deepcopy(rows[0])
    row["scores"]["voice"] = None
    metrics = calibration.evaluate(
        [row], {p.id: p.threshold for p in battery.BATTERY}, 0.95
    )
    assert metrics["mandatory_conjunction"]["record_false_reject"]["errors"] == 1
    assert metrics["per_parameter"]["voice"]["reliability"]["missing_scores"] == 1
    row["scores"]["voice"] = battery.BY_ID["voice"].threshold - 0.01
    metrics = calibration.evaluate(
        [row], {p.id: p.threshold for p in battery.BATTERY}, 0.95
    )
    assert metrics["mandatory_conjunction"]["record_false_reject"]["errors"] == 1


def test_report_includes_length_and_genre_strata_and_reliability():
    meta, rows, digest = dataset()
    report = calibration.run_calibration(meta, rows, digest, battery.BATTERY, policy())
    frozen = report["evaluations"]["frozen_test"]
    assert "501+" in frozen["strata"]["length"]
    assert "long report" in frozen["strata"]["genre"]
    assert frozen["per_parameter"]["faithful"]["reliability"]["bins"]
    assert report["confidence_policy"]["comparisons"] == 2 * (
        len(battery.EXPECTED_IDS) + 1
    )


def test_rewritten_report_cannot_promote_floors_without_intact_digest():
    meta, rows, digest = dataset()
    report = calibration.run_calibration(meta, rows, digest, battery.BATTERY, policy())
    report["status"] = "validated"
    report["label_source"] = "human"
    with pytest.raises(ValueError, match="digest"):
        make_battery.from_calibration(battery.BATTERY, report)


def test_actual_engine_with_injected_scores_cannot_prepare_production_calibration(
    tmp_path,
):
    import asyncio

    import engine
    from policy import preservation
    from state import RunState

    class InjectedScorer:
        async def score(self, text, shuffle_seed=None):
            return {
                p.id: 0.99 for p in battery.BATTERY if p.kind in engine.JEV_KINDS
            }, 0

        async def faithful(self, original, text):
            return 0.99, 0

        async def audit(self, original, text):
            _, questions = preservation.audit_request(original, text)
            return preservation.Audit(
                dict.fromkeys(questions, 0.99), tuple(questions)
            ), 0

    class UnusedWriter:
        async def rewrite(self, prompt, temperature):
            raise AssertionError("acceptable original should not be rewritten")

    run = tmp_path / "run"
    run.mkdir()
    original = "The service exports CSV files. It keeps the original column order."
    (run / "input.txt").write_text(original)
    state = RunState(cfg={}, source_text=original, out_dir=run)
    config = engine.Config(k=1, max_iters=1, polish=0, repair=False, contrast_share=0)
    assert (
        asyncio.run(
            engine.run(config, state, InjectedScorer(), UnusedWriter(), original)
        )
        == original
    )
    assert state.success and (run / "evaluation.json").exists()
    cases = tmp_path / "cases.jsonl"
    cases.write_text(
        json.dumps(
            {
                "id": "actual-engine",
                "family_id": "export-docs",
                "split": "development",
                "genre": "technical docs",
                "run_dir": "run",
            }
        )
        + "\n"
    )
    with pytest.raises(ValueError, match="injected"):
        calibration.prepare_annotations(cases, "offline-engine-integration")


def test_actual_engine_sdk_wire_evidence_imports_unlabeled_annotations(
    tmp_path, monkeypatch
):
    # Actual SDK serialization/validation and actual engine evidence, with every
    # HTTP response mocked. This is an integration test, never live calibration.
    import asyncio

    import httpx2
    import typesafe_sdk

    import engine
    from state import RunState

    client_class = typesafe_sdk.AsyncTypeSafeClient
    wire_calls = []

    def respond(request):
        payload = json.loads(request.content)
        wire_calls.append(payload)
        answers = {}
        for key, question in payload["questions"].items():
            if question["type"] == "score":
                levels = question["criteria"]
                probabilities = {str(i): 0.0 for i in range(len(levels))}
                probabilities["0"], probabilities[str(len(levels) - 1)] = 0.01, 0.99
                answers[key] = {
                    "type": "score",
                    "score": 0.99 * (len(levels) - 1),
                    "confidence": 0.99,
                    "probabilities": probabilities,
                    "legend": dict(enumerate(levels)),
                }
            else:
                # Rubric 3.0 asks style questions as "is the defect present?"; preservation gates keep "is it preserved?".
                pid = key.split("__")[0]
                defect_question = pid in battery.BY_ID and battery.BY_ID[pid].kind in (
                    "jev",
                    "hybrid",
                )
                answers[key] = {
                    "type": "noul",
                    "noul": 0.01 if defect_question else 0.99,
                }
        return httpx2.Response(
            200,
            json={
                "model": battery.DEFAULT_JUDGE,
                "usage": {"cost": 0},
                "answers": answers,
            },
        )

    def mocked_client(**kwargs):
        return client_class(**kwargs, transport=httpx2.MockTransport(respond))

    monkeypatch.setattr(typesafe_sdk, "AsyncTypeSafeClient", mocked_client)

    class UnusedWriter:
        async def rewrite(self, prompt, temperature):
            raise AssertionError("acceptable original should not be rewritten")

    run = tmp_path / "run"
    run.mkdir()
    original = "The service exports CSV files. It keeps the original column order."
    (run / "input.txt").write_text(original)
    state = RunState(cfg={}, source_text=original, out_dir=run)
    config = engine.Config(k=1, max_iters=1, polish=0, repair=False, contrast_share=0)

    async def execute():
        async with engine.JevScorer(
            "offline-test-key", request_dir=run / "requests"
        ) as scorer:
            return await engine.run(config, state, scorer, UnusedWriter(), original)

    assert asyncio.run(execute()) == original
    assert wire_calls and state.success
    cases = tmp_path / "cases.jsonl"
    cases.write_text(
        json.dumps(
            {
                "id": "sdk-wire-test",
                "family_id": "export-docs",
                "split": "development",
                "genre": "technical docs",
                "run_dir": "run",
            }
        )
        + "\n"
    )
    metadata, records = calibration.prepare_annotations(
        cases, "mocked-sdk-integration-test"
    )
    assert metadata["scorer"] == state.evaluation_metadata["scoring_context"]
    assert records[0]["hard_gates_pass"]
    assert set(records[0]["scores"]) == battery.EXPECTED_IDS
    assert all(value is None for value in records[0]["labels"].values())
    assert records[0]["document_acceptable"] is None
    assert records[0]["annotators"] == [] and records[0]["adjudicated"] is False
    assert records[0]["score_provenance"]["typed_response_count"] == len(wire_calls)
    evidence_path = run / "evaluation.json"
    evidence = json.loads(evidence_path.read_text())
    evidence["metadata"]["served_models"] = ["typesafe/jev-unpinned"]
    evidence_path.write_text(json.dumps(evidence))
    with pytest.raises(ValueError, match="served_models"):
        calibration.prepare_annotations(cases, "mismatched-served-model")
    evidence["metadata"]["served_models"] = [battery.DEFAULT_JUDGE]
    evidence_path.write_text(json.dumps(evidence))
    response_path = sorted((run / "requests").glob("*-response.json"))[0]
    original_response = response_path.read_text()
    response_path.write_text(
        json.dumps({"model": battery.DEFAULT_JUDGE, "answers": {}})
    )
    with pytest.raises(ValueError, match="typed answer IDs"):
        calibration.prepare_annotations(cases, "missing-typed-response")
    response_path.write_text(original_response)
    (run / "best.txt").write_text(original + " Unassessed addition.")
    with pytest.raises(ValueError, match="not bound"):
        calibration.prepare_annotations(cases, "tampered-engine-output")


def test_successful_promotion_requires_negative_and_positive_family_coverage_for_every_rule():
    # In-memory simulation of the statistical contract, not a human dataset or
    # a claim that any production evaluator was calibrated by this test.
    metadata, fixture, _ = dataset()
    metadata["label_source"] = "human"
    metadata["scorer"].update(
        evaluator_adapter="typesafe_sdk", evidence_origin="typesafe_sdk"
    )
    rows = []
    for split, count in (("development", 1), ("calibration", 65), ("frozen_test", 210)):
        for acceptable in (False, True):
            for index in range(count):
                row = copy.deepcopy(fixture[0])
                row.update(
                    id=f"{split}-{acceptable}-{index}",
                    family_id=f"{split}-{acceptable}-{index}",
                    split=split,
                    labels={pid: acceptable for pid in battery.EXPECTED_IDS},
                    scores={
                        pid: 0.95 if acceptable else 0.2 for pid in battery.EXPECTED_IDS
                    },
                    document_acceptable=acceptable,
                    label_origin="human",
                    annotators=["test-reviewer-a", "test-reviewer-b"],
                    adjudicated=True,
                    score_provenance={
                        "served_models": [battery.DEFAULT_JUDGE],
                        "typed_response_count": 1,
                        "raw_evidence_digest": calibration.canonical_digest(
                            "mocked statistical test"
                        ),
                    },
                )
                row["original"] = row["text"] = (
                    f"Simulated independent source {row['id']}."
                )
                row["word_count"] = len(row["text"].split())
                rows.append(row)
    metadata["frozen_test_digest"] = calibration.frozen_digest(rows)
    report = calibration.run_calibration(
        metadata, rows, "simulated-test-data", battery.BATTERY, policy()
    )
    assert report["status"] == "validated"
    promoted = make_battery.from_calibration(battery.BATTERY, report)
    assert len(promoted) == len(battery.EXPECTED_IDS) and all(
        p.required and p.calibration_status == "validated" for p in promoted
    )
    assert all(p.calibration_context == metadata["scorer"] for p in promoted)
    # Lose negative evidence for just one requirement: all-parameter promotion fails.
    for row in rows:
        row["labels"]["voice"] = True
    metadata["frozen_test_digest"] = calibration.frozen_digest(rows)
    incomplete = calibration.run_calibration(
        metadata, rows, "simulated-test-data", battery.BATTERY, policy()
    )
    assert incomplete["status"] == "insufficient_data"
    with pytest.raises(ValueError, match="validated"):
        make_battery.from_calibration(battery.BATTERY, incomplete)
