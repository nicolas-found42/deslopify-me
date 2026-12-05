//! Background HTTP requests for a Studio run. Rendering consumes cached messages.

use crate::api::{Client, ClientError, RunResult, RunStatus, StartRun, StopMode};
use reqwest::StatusCode;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    thread,
    time::Duration,
};

pub(super) enum Event {
    Started(String),
    Status(Box<RunStatus>),
    Finished(RunResult),
    StartFailed(StartFailure),
    Lost,
    RequestFailed(String),
}

pub(super) const START_CONNECTION_HELP: &str = "Could not reach the editing service. Select Start to retry. If it still fails, copy your draft before reopening Studio.";

pub(super) enum StartFailure {
    Rejected(String),
    Unconfirmed(String),
}

impl From<ClientError> for StartFailure {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Transport(_) | ClientError::InvalidResponse(_) => Self::Unconfirmed(
                "Could not confirm the run. Select Retry start to use the original draft and helpers.".into(),
            ),
            ClientError::Http { status, .. } if status == StatusCode::UNAUTHORIZED => {
                Self::Rejected("The editing service rejected the connection. Copy your draft, check the API token, then reopen Studio.".into())
            }
            ClientError::Http { status, .. } if status == StatusCode::METHOD_NOT_ALLOWED => {
                Self::Rejected("This editing service needs an update. Copy your draft before updating it and reopening Studio.".into())
            }
            ClientError::Http { status, message } if status.is_server_error() => {
                Self::Unconfirmed(format!("{message} Select Retry start to use the original draft and helpers."))
            }
            _ => Self::Rejected(error.to_string()),
        }
    }
}

pub(super) struct Submission {
    id: uuid::Uuid,
    pub input: StartRun,
    pub draft_revision: u64,
}

impl Submission {
    pub(super) fn new(input: StartRun, draft_revision: u64) -> Self {
        Self {
            id: uuid::Uuid::new_v4(),
            input,
            draft_revision,
        }
    }
}

pub(super) struct Run {
    client: Client,
    commands: Sender<StopMode>,
    pub events: Receiver<Event>,
    pub id: Option<String>,
    pub out_dir: Option<PathBuf>,
    pub result: Option<RunResult>,
}

impl Run {
    #[cfg(test)]
    pub(super) fn fixture(messages: impl IntoIterator<Item = Event>) -> Self {
        let (commands, _) = mpsc::channel();
        let (send, events) = mpsc::channel();
        for message in messages {
            assert!(send.send(message).is_ok());
        }
        Self {
            client: Client::new("http://127.0.0.1:1", "studio-fixture").unwrap(),
            commands,
            events,
            id: None,
            out_dir: None,
            result: None,
        }
    }

    pub(super) fn start(client: Client, submission: Arc<Submission>) -> Result<Self, String> {
        let (commands, requests) = mpsc::channel();
        let (send, events) = mpsc::sync_channel(8);
        let worker = client.clone();
        thread::Builder::new()
            .name("studio-api".into())
            .spawn(
                move || match worker.start_with_id(submission.id, &submission.input) {
                    Ok(created) => {
                        let id = created.id;
                        if !watch(&worker, &id, &requests, &send) {
                            let _ = worker.stop(&id, StopMode::Now);
                            let _ = worker.forget(&id);
                        }
                    }
                    Err(error) => {
                        let _ = send.send(Event::StartFailed(error.into()));
                    }
                },
            )
            .map_err(|error| {
                format!("Could not start the editing connection. Select Start to retry. ({error})")
            })?;
        Ok(Self {
            client,
            commands,
            events,
            id: None,
            out_dir: None,
            result: None,
        })
    }

    pub(super) fn stop(&self, mode: StopMode) -> bool {
        self.commands.send(mode).is_ok()
    }
}

/// True when the worker can finish without asking the service to stop an abandoned run.
fn watch(
    client: &Client,
    id: &str,
    requests: &Receiver<StopMode>,
    events: &SyncSender<Event>,
) -> bool {
    if events.send(Event::Started(id.into())).is_err() {
        return false;
    }
    let mut stop = None;
    let mut last_error = None;
    loop {
        let status = match stop.take() {
            Some(mode) => {
                last_error = None;
                client.stop(id, mode).and_then(|()| client.status(id))
            }
            None => client.status(id),
        };
        let result = match status {
            Ok(status) => {
                let finished = !status.running;
                if events.send(Event::Status(Box::new(status))).is_err() {
                    return false;
                }
                if finished {
                    match client.result(id) {
                        Ok(result) => return events.send(Event::Finished(result)).is_ok(),
                        Err(error) => Err(error),
                    }
                } else {
                    Ok(())
                }
            }
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => last_error = None,
            Err(error) if error.status() == Some(StatusCode::NOT_FOUND) => {
                let _ = events.send(Event::Lost);
                return true;
            }
            Err(error) => {
                let message = error.to_string();
                if last_error.as_ref() != Some(&message) {
                    last_error = Some(message.clone());
                    if events.send(Event::RequestFailed(message)).is_err() {
                        return false;
                    }
                }
            }
        }
        stop = match requests.recv_timeout(Duration::from_millis(120)) {
            Ok(mode) => Some(mode),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return false,
        };
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if let Some(id) = self.id.take().filter(|_| self.result.is_some()) {
            let client = self.client.clone();
            thread::spawn(move || {
                let _ = client.forget(&id);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_run_is_terminal_for_the_worker() {
        let service = crate::api::LocalServer::start().unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let (commands, requests) = mpsc::channel();
        drop(commands);
        let (send, events) = mpsc::sync_channel(8);
        assert!(watch(&service.client(), &id, &requests, &send));
        assert!(matches!(events.try_recv(), Ok(Event::Started(started)) if started == id));
        assert!(matches!(events.try_recv(), Ok(Event::Lost)));
        assert!(events.try_recv().is_err());
    }
}
