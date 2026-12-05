//! Provider configuration and optional connection tests owned by the editing service.

use super::{ApiResult, EDITING_PROFILE, blocking, error};
use crate::providers::{self, ChatGenerator, Member, ModelInfo, ProviderError};
use axum::{
    Extension, Json,
    extract::{Path, Query},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

const TEST_PROMPT: &str = "CURRENT TEXT:\nIt is, truly, a robust and seamless tool.\n\nFOCUS FOR THIS ATTEMPT: Cut filler and stock words. Change nothing else.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderReadiness {
    pub id: String,
    pub connection: String,
    pub problem: Option<String>,
    pub sign_in_help: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum HelperTest {
    Passed { seconds: f64, words: usize },
    Failed { headline: String, detail: String },
    Skipped { reason: String },
}

pub(super) async fn readiness(
    Extension(shutdown): Extension<CancellationToken>,
) -> ApiResult<Json<Vec<ProviderReadiness>>> {
    during_service(
        &shutdown,
        blocking("Could not check provider readiness.", || {
            Ok(Json(
                providers::PROVIDERS
                    .iter()
                    .map(|provider| {
                        let problem = provider.setup_problem();
                        ProviderReadiness {
                            id: provider.id.into(),
                            connection: provider.connection_label_for(problem.is_none()).into(),
                            sign_in_help: problem
                                .is_none()
                                .then(|| provider.sign_in_help())
                                .flatten(),
                            problem,
                        }
                    })
                    .collect(),
            ))
        }),
    )
    .await
}

#[derive(Deserialize)]
pub(super) struct CatalogQuery {
    #[serde(default)]
    refresh: bool,
}

pub(super) async fn models(
    Extension(shutdown): Extension<CancellationToken>,
    Path(provider): Path<String>,
    Query(query): Query<CatalogQuery>,
) -> ApiResult<Json<Vec<ModelInfo>>> {
    during_service(
        &shutdown,
        blocking("Could not load the model list.", move || {
            providers::list_models(&provider, query.refresh)
                .map(Json)
                .map_err(catalog_error)
        }),
    )
    .await
}

#[derive(Deserialize)]
pub(super) struct ReasoningQuery {
    model: String,
}

pub(super) async fn reasoning(
    Extension(shutdown): Extension<CancellationToken>,
    Path(provider): Path<String>,
    Query(query): Query<ReasoningQuery>,
) -> ApiResult<Json<Option<ModelInfo>>> {
    during_service(
        &shutdown,
        blocking("Could not check the model's thinking levels.", move || {
            providers::lookup_model_reasoning(&provider, &query.model, false)
                .map(Json)
                .map_err(catalog_error)
        }),
    )
    .await
}

pub(super) async fn test(
    Extension(shutdown): Extension<CancellationToken>,
    Json(member): Json<Member>,
) -> ApiResult<Json<HelperTest>> {
    during_service(&shutdown, async { Ok(Json(test_helper(&member).await)) }).await
}

async fn during_service<T>(
    shutdown: &CancellationToken,
    response: impl Future<Output = ApiResult<T>>,
) -> ApiResult<T> {
    tokio::select! {
        _ = shutdown.cancelled() => Err(error(StatusCode::SERVICE_UNAVAILABLE, "The editing service is stopping.")),
        result = response => result,
    }
}

async fn test_helper(member: &Member) -> HelperTest {
    if let Some(reason) = member.call_problem() {
        return HelperTest::Skipped { reason };
    }
    let provider = providers::provider(&member.provider).expect("validated provider");
    if let Some(reason) = provider.setup_problem() {
        return HelperTest::Skipped { reason };
    }
    let key = provider.key().unwrap_or_default();
    let writer = match ChatGenerator::for_member(member, &key, None, EDITING_PROFILE) {
        Ok(writer) => writer,
        Err(error) => return test_failure(&error, &key),
    };
    let started = Instant::now();
    match writer.rewrite_async(TEST_PROMPT, 0.2, |_| {}).await {
        Ok(reply) => HelperTest::Passed {
            seconds: started.elapsed().as_secs_f64(),
            words: crate::preservation::word_count(&reply.text),
        },
        Err(error) => test_failure(&error, &key),
    }
}

fn catalog_error(failure: ProviderError) -> super::ApiError {
    error(StatusCode::BAD_GATEWAY, redact(&failure.message, ""))
}

fn redact(message: &str, request_key: &str) -> String {
    let mut secrets: Vec<_> = providers::PROVIDERS
        .iter()
        .filter_map(|provider| provider.key())
        .collect();
    secrets.push(request_key.into());
    secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    let mut reason = message.to_owned();
    for secret in secrets.iter().filter(|secret| !secret.is_empty()) {
        reason = reason.replace(secret, "[key hidden]");
    }
    reason
}

/// A failed test in plain words, with every known API key hidden.
fn test_failure(error: &ProviderError, request_key: &str) -> HelperTest {
    if error.name == "AuthenticationError" && error.status_code.is_none() {
        return HelperTest::Failed {
            headline: "Sign-in needed".into(),
            detail: redact(&error.message, request_key),
        };
    }
    if error.name == "TimeoutError" {
        return HelperTest::Failed {
            headline: "No answer in time".into(),
            detail: "The helper did not reply in time. Try again.".into(),
        };
    }
    let reason = redact(&error.message, request_key);
    let lower = reason.to_lowercase();
    let headline = match error.status_code {
        Some(401) => "Check the API key in the editing service.",
        Some(402) => "Check the provider account for credit or usage limits.",
        _ if lower.contains("balance") || lower.contains("quota") => {
            "Check the provider account for credit or usage limits."
        }
        Some(403 | 404) => "Check that your provider account can use this model.",
        Some(429) => "The provider limited this call. Wait and try again.",
        _ if error.name == "RateLimitError" => {
            "The provider limited this call. Wait and try again."
        }
        _ => "Check the provider message and try again.",
    };
    HelperTest::Failed {
        headline: headline.into(),
        detail: reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_helper_tests_hide_keys_before_serialization() {
        let key = "fixture-key-123";
        let error = ProviderError {
            status_code: Some(429),
            ..ProviderError::new("RateLimitError", format!("slow down {key}"))
        };
        let report = serde_json::to_string(&test_failure(&error, key)).unwrap();
        assert!(report.contains("limited"));
        assert!(report.contains("[key hidden]"));
        assert!(!report.contains(key));
    }
}
