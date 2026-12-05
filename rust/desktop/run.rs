//! Background HTTP requests for a Studio run. Rendering consumes cached messages.

use crate::api::{Client, RunResult, RunStatus, StartRun, StopMode};
use reqwest::StatusCode;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender},
    thread,
    time::Duration,
};

pub(super) enum Event {
    Started(String),
    Status(Box<RunStatus>),
    Finished(RunResult),
    StartFailed(String),
    Lost,
    RequestFailed(String),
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
    pub(super) fn completed_fixture(status: RunStatus, result: RunResult) -> Self {
        Self::fixture([Event::Status(Box::new(status)), Event::Finished(result)])
    }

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

    pub(super) fn start(client: Client, input: StartRun) -> Result<Self, String> {
        let (commands, requests) = mpsc::channel();
        let (send, events) = mpsc::sync_channel(8);
        let worker = client.clone();
        thread::Builder::new()
            .name("studio-api".into())
            .spawn(move || match worker.start(&input) {
                Ok(created) => {
                    let id = created.id;
                    if !watch(&worker, &id, &requests, &send) {
                        let _ = worker.stop(&id, StopMode::Now);
                        let _ = worker.forget(&id);
                    }
                }
                Err(error) => {
                    let _ = send.send(Event::StartFailed(error.to_string()));
                }
            })
            .map_err(|error| format!("Could not start the editing API client: {error}"))?;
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
