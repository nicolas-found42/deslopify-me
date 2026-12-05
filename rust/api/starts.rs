//! Starting a run by request ID gives retries the original outcome.

use super::{ApiResult, Entry, RunCreated, Service, StartRun, blocking, error};
use crate::runner;
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct StartRequests(Mutex<HashMap<Uuid, Arc<StartSlot>>>);

struct StartSlot {
    fingerprint: [u8; 32],
    result: OnceLock<ApiResult<String>>,
}

impl StartRequests {
    fn submit(
        &self,
        key: Uuid,
        input: &StartRun,
        create: impl FnOnce() -> ApiResult<String>,
    ) -> ApiResult<String> {
        let body = serde_json::to_vec(input).map_err(|_| {
            error(
                StatusCode::BAD_REQUEST,
                "The run request could not be encoded.",
            )
        })?;
        let fingerprint = Sha256::digest(body).into();
        let slot = self
            .0
            .lock()
            .expect("start requests")
            .entry(key)
            .or_insert_with(|| {
                Arc::new(StartSlot {
                    fingerprint,
                    result: OnceLock::new(),
                })
            })
            .clone();
        if slot.fingerprint != fingerprint {
            return Err(error(
                StatusCode::CONFLICT,
                "This start request already belongs to a different draft or team.",
            ));
        }
        // Run creation may touch disk or start a worker. Only callers with the same ID wait here.
        slot.result.get_or_init(create).clone()
    }
}

pub(super) async fn create_run(
    State(service): State<Arc<Service>>,
    Json(input): Json<StartRun>,
) -> ApiResult<(StatusCode, Json<RunCreated>)> {
    start(service, input, None).await
}

pub(super) async fn create_identified_run(
    State(service): State<Arc<Service>>,
    Path(key): Path<String>,
    Json(input): Json<StartRun>,
) -> ApiResult<(StatusCode, Json<RunCreated>)> {
    let key = Uuid::parse_str(&key)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "Invalid start request ID."))?;
    start(service, input, Some(key)).await
}

async fn start(
    service: Arc<Service>,
    input: StartRun,
    key: Option<Uuid>,
) -> ApiResult<(StatusCode, Json<RunCreated>)> {
    blocking("Could not start the run.", move || {
        let create = || create_entry(&service, &input);
        let id = match key {
            Some(key) => service.starts.submit(key, &input, create),
            None => create(),
        }?;
        Ok((StatusCode::CREATED, Json(RunCreated { id })))
    })
    .await
}

fn create_entry(service: &Service, input: &StartRun) -> ApiResult<String> {
    if input.team.is_none() && input.backup.is_some() {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Supply a team to specify a backup helper.",
        ));
    }
    let (settings, folder) = if let Some((settings, folder)) = &service.defaults.study {
        (settings.clone(), Some(folder.as_path()))
    } else {
        let mut settings = input
            .team
            .as_deref()
            .map_or_else(runner::load_settings, |team| {
                runner::editing_settings(team, input.backup.as_ref())
            });
        settings["profile"] = json!(super::EDITING_PROFILE);
        (settings, None)
    };
    let run = runner::start(&settings, &input.text, folder)
        .map_err(|message| error(StatusCode::UNPROCESSABLE_ENTITY, message))?;
    let id = Uuid::new_v4().to_string();
    service
        .runs
        .lock()
        .expect("run store")
        .insert(id.clone(), Entry { run, result: None });
    Ok(id)
}
