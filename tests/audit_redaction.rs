use deslopify_me::preservation::{Audit, Source, audit_requests, check};
use serde_json::json;

#[test]
fn moving_a_redaction_keeps_the_marker_but_requires_its_original_referent() {
    for (original, rewrite, start, end) in [
        (
            "Witness A [NAME WITHHELD] checked the latch.\r\nWitness B copied the note.\r\n",
            "Witness A checked the latch.\r\nWitness B [NAME WITHHELD] copied the note.\r\n",
            10,
            25,
        ),
        (
            "Witness A \"[NAME WITHHELD]\" checked the latch.\r\nWitness B copied the note.\r\n",
            "Witness A checked the latch.\r\nWitness B \"[NAME WITHHELD]\" copied the note.\r\n",
            11,
            26,
        ),
    ] {
        for profile in ["general", "academic"] {
            assert!(check(rewrite, &Source::of(original, profile)).is_empty());
        }
        for scope in ["full", "document"] {
            let requests = audit_requests(original, rewrite, scope).unwrap();
            let (state, questions) = requests
                .iter()
                .find(|(_, questions)| questions.contains_key("redaction_0"))
                .expect("redaction must receive its own referent question");
            assert!(questions.keys().eq(["redaction_0"]));
            assert_eq!(state["original"], original);
            assert_eq!(state["rewrite"], rewrite);
            let marker = &state["original_redactions"][0];
            assert_eq!(marker["text"], "[NAME WITHHELD]");
            assert_eq!(marker["occurrence"], 1);
            assert_eq!(marker["start"], start);
            assert_eq!(marker["end"], end);
            assert!(
                questions["redaction_0"]["instructions"]
                    .as_str()
                    .unwrap()
                    .contains("same person, detail, or claim")
            );

            let expected: Vec<_> = requests
                .iter()
                .flat_map(|(_, questions)| questions.keys().cloned())
                .collect();
            let probabilities = expected
                .iter()
                .map(|id| {
                    (
                        id.clone(),
                        json!(if id == "redaction_0" { 0.02 } else { 0.99 }),
                    )
                })
                .collect();
            assert!(
                !Audit {
                    expected,
                    probabilities
                }
                .accepted()
            );
        }
    }
}
