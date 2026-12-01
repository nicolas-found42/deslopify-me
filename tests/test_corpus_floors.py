import json
import random

import battery
import corpus_floors
import make_battery


def rows(pids, human_scores, ai_scores):
    out = []
    for i, s in enumerate(human_scores):
        out.append({"key": f"human:{i:016x}", "kind": "human", "group": "g", "scores": {p: s for p in pids}})
    for i, s in enumerate(ai_scores):
        out.append({"key": f"ai:{i:016x}", "kind": "ai", "group": "g", "pair": str(i), "scores": {p: s for p in pids}})
        out.append({"key": f"edited:{i:016x}", "kind": "edited", "group": "g", "pair": str(i), "scores": {p: min(1.0, s + .1) for p in pids}})
    return out


def test_floor_is_the_human_second_percentile_kept_inside_typesafes_band(monkeypatch):
    monkeypatch.setattr(corpus_floors, "_sha256", lambda path: "x")
    rng = random.Random(1)
    pids = ["voice"]
    clean = rows(pids, [rng.uniform(.6, 1) for _ in range(400)], [rng.uniform(0, .5) for _ in range(100)])
    result = corpus_floors.derive(clean)
    floor = result["parameters"]["voice"]["floor"]
    assert .60 <= floor <= .70
    assert result["parameters"]["voice"]["human_false_reject_B"] < .10  # ~2% target; 200 per half and 2-decimal rounding add noise
    assert result["parameters"]["voice"]["auc_human_vs_ai"] > .95
    noisy = rows(pids, [rng.uniform(0, 1) for _ in range(400)], [rng.uniform(0, 1) for _ in range(100)])
    low = corpus_floors.derive(noisy)["parameters"]["voice"]
    assert low["floor"] == corpus_floors.POLICY["min_floor"] and low["clamped_low"]  # never passes P(defect) >= 0.70
    strict = rows(pids, [.99] * 400, [.2] * 100)
    assert corpus_floors.derive(strict)["parameters"]["voice"]["floor"] == corpus_floors.POLICY["max_floor"]  # never stricter than 0.70


def test_half_a_chooses_and_half_b_reports():
    keys = [f"human:{i:016x}" for i in range(10)]
    halves = {corpus_floors._half({"key": k}) for k in keys}
    assert halves == {0, 1}


def test_floors_for_another_rubric_are_ignored(tmp_path, monkeypatch):
    stale = {"rubric_hash": "not-this-rubric", "parameters": {p: {"floor": .31} for p in battery.EXPECTED_IDS}}
    path = tmp_path / "proxy_floors.json"
    path.write_text(json.dumps(stale))
    monkeypatch.setattr(corpus_floors, "FLOORS_FILE", path)
    params, _ = make_battery.build()
    assert all(p.threshold == make_battery.DEFAULT_FLOOR and p.floor_origin == "provisional_policy" for p in params if p.id != "faithful")
    current = {"rubric_hash": battery.rubric_hash(params), "parameters": {"voice": {"floor": .42}}}
    path.write_text(json.dumps(current))
    params, notes = make_battery.build()
    voice = next(p for p in params if p.id == "voice")
    assert voice.threshold == .42 and voice.floor_origin.startswith("proxy_corpus:")
    faithful = next(p for p in params if p.id == "faithful")
    assert faithful.threshold == make_battery.preservation.AUTO_ACCEPT and faithful.floor_origin == "semantic_audit_floor"
