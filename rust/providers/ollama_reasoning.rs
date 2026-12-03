//! Translate the model's /api/show thinking descriptor into choices accepted by Chat Completions.
use super::{ReasoningCapabilities, ReasoningEffort};
use serde_json::Value;

pub(super) fn from_show(payload: &Value) -> Option<ReasoningCapabilities> {
    use ReasoningEffort::{High, Low, Max, Medium, Minimal, Off, On, XHigh};

    let mut efforts = Vec::new();
    if let Some(values) = payload["thinking"]["values"].as_array() {
        // The compatibility endpoint maps a boolean On through a named effort only
        // for a purely boolean model. Mixed descriptors need their exact named levels.
        let has_named_levels = values.iter().any(Value::is_string);
        if values.contains(&Value::Bool(false)) {
            efforts.push(Off);
        }
        if !has_named_levels && values.contains(&Value::Bool(true)) {
            efforts.push(On);
        }
        for (name, effort) in [
            ("minimal", Minimal),
            ("low", Low),
            ("medium", Medium),
            ("high", High),
            ("xhigh", XHigh),
            ("ultra", ReasoningEffort::Ultra),
            ("max", Max),
        ] {
            if values.iter().any(|value| value == name) {
                efforts.push(effort);
            }
        }
        if efforts == [Off] {
            efforts.clear();
        }
    } else if payload["capabilities"]
        .as_array()?
        .iter()
        .any(|value| value == "thinking")
    {
        // Older servers can list the capability without describing its accepted values.
        return None;
    }
    Some(ReasoningCapabilities {
        efforts,
        temperature: None,
        response_format: None,
        max_output: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ReasoningEffort::{High, Low, Off, On};
    use serde_json::json;

    #[test]
    fn ollama_show_distinguishes_named_boolean_and_unknown_controls() {
        for (values, expected) in [
            (json!([false, true]), vec![Off, On]),
            (json!(["low", "high"]), vec![Low, High]),
            (json!([false, true, "low", "high"]), vec![Off, Low, High]),
            (json!([false]), vec![]),
        ] {
            assert_eq!(
                from_show(&json!({"thinking":{"values":values}}))
                    .unwrap()
                    .efforts,
                expected
            );
        }
        assert!(from_show(&json!({"capabilities":["completion","thinking"]})).is_none());
        assert!(
            from_show(&json!({"capabilities":["completion"]}))
                .unwrap()
                .efforts
                .is_empty()
        );
    }
}
