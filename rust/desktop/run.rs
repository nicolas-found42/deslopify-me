//! Background HTTP requests for a Studio run. Rendering consumes cached messages.

use crate::api::{Client, RunResult, RunStatus, StartRun, StopMode};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

pub(super) enum Event {
    Started(String),
    Status(Box<RunStatus>),
    Finished(RunResult),
    StartFailed(String),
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
    pub(super) fn fixture(status: RunStatus, result: Option<RunResult>) -> Self {
        let (commands, _) = mpsc::channel();
        let (send, events) = mpsc::channel();
        assert!(send.send(Event::Status(Box::new(status))).is_ok());
        if let Some(result) = result {
            assert!(send.send(Event::Finished(result)).is_ok());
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
            .spawn(move || {
                let created = match worker.start(&input) {
                    Ok(created) => created,
                    Err(error) => {
                        let _ = send.send(Event::StartFailed(error));
                        return;
                    }
                };
                let id = created.id;
                if send.send(Event::Started(id.clone())).is_err() {
                    let _ = worker.stop(&id, StopMode::Now);
                    return;
                }
                let mut last_error = None;
                loop {
                    let status = worker.status(&id);
                    let result = match status {
                        Ok(status) => {
                            let finished = !status.running;
                            if send.send(Event::Status(Box::new(status))).is_err() {
                                let _ = worker.stop(&id, StopMode::Now);
                                return;
                            }
                            if finished {
                                match worker.result(&id) {
                                    Ok(result) => {
                                        let _ = send.send(Event::Finished(result));
                                        return;
                                    }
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
                        Err(error) if last_error.as_ref() != Some(&error) => {
                            last_error = Some(error.clone());
                            if send.send(Event::RequestFailed(error)).is_err() {
                                let _ = worker.stop(&id, StopMode::Now);
                                return;
                            }
                        }
                        Err(_) => {}
                    }
                    match requests.recv_timeout(Duration::from_millis(120)) {
                        Ok(mode) => {
                            if let Err(error) = worker.stop(&id, mode) {
                                let _ = send.send(Event::RequestFailed(error));
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => {
                            let _ = worker.stop(&id, StopMode::Now);
                            return;
                        }
                    }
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
