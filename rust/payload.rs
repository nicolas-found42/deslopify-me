//! Identities used when regenerating saved native evaluation requests.

use serde_json::Value;

pub(crate) const WRITER_PROMPT_VERSION: &str = "3.1";
pub(crate) const SEMANTIC_AUDIT_VERSION: &str = "3.0";
pub(crate) const NATIVE_PAYLOAD_VERSION: u64 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Version {
    Legacy,
    Current,
}

impl Version {
    pub(crate) fn from_context(context: &Value) -> Result<Self, &'static str> {
        let versions = (
            context["prompt_version"].as_str(),
            context["normalizer_version"].as_str(),
            context["segmenter_version"].as_str(),
            context["semantic_audit_version"].as_str(),
        );
        match versions {
            (Some("3.0"), Some("2.0"), Some("2.0"), Some("2.0")) => Ok(Self::Legacy),
            (
                Some(WRITER_PROMPT_VERSION),
                Some(crate::spec::NORMALIZER_VERSION),
                Some(crate::units::SEGMENTER_VERSION),
                Some(SEMANTIC_AUDIT_VERSION),
            ) => Ok(Self::Current),
            _ => Err("unknown recorded evaluation payload version"),
        }
    }

    pub(crate) fn matches_receipt(self, receipt: &Value) -> bool {
        match self {
            Self::Legacy => receipt.get("payload_version").is_none(),
            Self::Current => receipt["payload_version"] == NATIVE_PAYLOAD_VERSION,
        }
    }
}
