use super::*;

#[test]
fn report_and_watcher_render_an_active_run() {
    let events = [
        json!({"kind": "run_start", "t": 0}),
        json!({"kind": "writers_throttled", "iteration": 1, "wait": 3, "t": 4}),
        json!({"kind": "try", "outcome": "scored", "t": 8, "ts": 7,
               "stages": {"queue": 0.5, "writer": 1, "score": 5}}),
    ];
    let run = TextRun {
        name: "sample".to_owned(),
        summary: summarize(&events, false),
        live: Live::read(&events, 10.0, false),
    };
    let report = super::super::render(&run.name, &run.summary, 100);
    let details = run.detail();
    let watcher = details
        .iter()
        .map(|(_, line)| line.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let header = "Time spent across all tries\nTries can run at the same time.";
    let queue = "Wait for a free slot (queue) · 0.5s";
    let writer = "Write the edit (writer) · 1.0s";
    let score = "Score parameters (score) · 5.0s";
    assert!(report.contains(&format!("{header}\n{queue}\n{writer}\n{score}")));
    assert!(watcher.contains(&format!("{header}\n{score}\n{writer}")));
    assert!(!watcher.contains(queue));
    assert!(report.contains("Time since start 8.0s"));
    assert!(watcher.contains("Time since start 11s"));
    for view in [&report, &watcher] {
        assert!(view.contains("Where tries ended\nParameters scored (scored) · 1"));
        assert!(
            view.contains("rounds mostly throttled (not counted toward patience): [1], waited 3s")
        );
        assert!(!view.contains("Recorded cost"));
        assert!(!view.contains("still running"));
    }
}
