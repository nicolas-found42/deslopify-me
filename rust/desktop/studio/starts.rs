//! Starting, retrying, and confirming a single logical editing run.

use super::{Run, Severity, Studio, Submission};
use crate::{
    api::StartRun,
    desktop::run::{START_CONNECTION_HELP, StartFailure},
};
use eframe::egui;
use std::sync::Arc;

impl Studio {
    pub(in crate::desktop) fn has_unconfirmed_start(&self) -> bool {
        self.pending_start.is_some()
    }

    pub(super) fn start(&mut self) {
        if self.running() {
            return;
        }
        if self.price_edit.is_some() {
            self.stage = 1;
            self.notify(
                "Save or cancel the price change before starting.",
                Severity::Warning,
            );
            return;
        }
        let submission = match &self.pending_start {
            Some(submission) => submission.clone(),
            None => {
                let problems = self.setup.problems(&self.draft.text);
                if let Some(problem) = problems.into_iter().next() {
                    self.stage = usize::from(!crate::preservation::is_blank(&self.draft.text));
                    self.start_problem = None;
                    self.notify(problem, Severity::Warning);
                    return;
                }
                Arc::new(Submission::new(
                    StartRun {
                        text: self.draft.text.clone(),
                        team: Some(self.setup.team.clone()),
                        backup: self.setup.fallback.clone(),
                    },
                    self.draft.revision(),
                ))
            }
        };
        let Some(client) = self.client.clone() else {
            self.start_problem = Some(START_CONNECTION_HELP.into());
            self.stage = 1;
            return;
        };
        match Run::start(client, submission.clone()) {
            Ok(run) => {
                self.pending_start = Some(submission);
                self.replace_run(Some(run));
                self.tour = None;
            }
            Err(error) => {
                self.start_problem = Some(error);
                self.stage = 1;
            }
        }
    }

    pub(super) fn start_confirmed(&mut self, id: String) {
        if let Some(run) = &mut self.run {
            run.id = Some(id);
        }
        if let Some(submission) = self.pending_start.take()
            && submission.draft_revision == self.draft.revision()
        {
            self.draft.checkpoint(&submission.input.text);
        }
        self.save_team();
    }

    pub(super) fn start_failed(&mut self, ctx: &egui::Context, failure: StartFailure) {
        let problem = match failure {
            StartFailure::Rejected(message) => {
                self.pending_start = None;
                message
            }
            StartFailure::Unconfirmed(message) => message,
        };
        self.leave_run(ctx, problem);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::Client, providers::Member, runner};
    use std::{
        io::{BufRead, BufReader, Read},
        net::{Shutdown, TcpListener},
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn a_lost_acknowledgment_retries_the_original_request_even_if_the_draft_changes() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                assert!(line.starts_with("PUT /v1/runs/"));
                let key = line.split_whitespace().nth(1).unwrap().to_owned();
                let mut length = None;
                loop {
                    line.clear();
                    assert_ne!(stream.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("Content-Length")
                    {
                        length = Some(value.trim().parse().unwrap());
                    }
                }
                let mut body = vec![0; length.unwrap()];
                stream.read_exact(&mut body).unwrap();
                requests.push((key, body));
                stream.get_ref().shutdown(Shutdown::Both).unwrap();
            }
            requests
        });

        let member = Member::from_spec("groq:fixture").with_price(Some(1.), Some(1.), false);
        let settings = runner::editing_settings(&[member], None);
        let mut studio = Studio::new(&settings);
        studio.client = Some(Client::new(&base, "fixture-token").unwrap());
        let ctx = egui::Context::default();
        for text in ["The first draft.", "A different draft."] {
            studio.draft.text = text.into();
            studio.start();
            let deadline = Instant::now() + Duration::from_secs(5);
            while studio.running() {
                assert!(Instant::now() < deadline);
                studio.poll(&ctx);
                thread::sleep(Duration::from_millis(2));
            }
            assert!(studio.has_unconfirmed_start());
            assert!(
                studio
                    .start_problem
                    .as_deref()
                    .unwrap()
                    .contains("Retry start")
            );
        }

        let requests = server.join().unwrap();
        assert_eq!(requests[0], requests[1]);
        let submitted: StartRun = serde_json::from_slice(&requests[0].1).unwrap();
        assert_eq!(submitted.text, "The first draft.");
    }
}
