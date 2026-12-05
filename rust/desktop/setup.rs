//! The draft, the helper team and its connection tests: everything before a run starts.

use crate::{
    api::{Client, ClientError, HelperTest, ProviderReadiness},
    providers::{self, Member, ModelInfo, PriceOverride, ReasoningEffort},
    runner,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

pub(super) use crate::api::EDITING_PROFILE as STUDIO_PROFILE;

#[derive(Clone, Debug, PartialEq)]
pub enum TestStatus {
    Testing,
    Finished(HelperTest),
}

type Lookup = Receiver<Result<Option<ModelInfo>, ClientError>>;
type Readiness = Receiver<Result<Vec<ProviderReadiness>, ClientError>>;
const MAX_TEST_WORKERS: usize = 8;

pub struct Setup {
    pub team: Vec<Member>,
    pub fallback: Option<Member>,
    pub status: HashMap<String, TestStatus>,
    /// Notes from a reasoning lookup, by writer spec.
    pub effort_notes: HashMap<String, String>,
    checks: Option<Receiver<(Member, HelperTest)>>,
    readiness: HashMap<String, ProviderReadiness>,
    pending_readiness: Option<Readiness>,
    pub readiness_error: Option<String>,
    lookups: HashMap<String, Lookup>,
}

impl Setup {
    pub fn new(settings: &Value) -> Self {
        let mut team: Vec<Member> =
            serde_json::from_value(settings["team"].clone()).unwrap_or_default();
        let mut fallback: Option<Member> =
            serde_json::from_value(settings["escalate"].clone()).unwrap_or_default();
        providers::normalize_reasoning(&mut team, fallback.as_mut());
        // A run uses the last entry for each model. Keep older saved copies in sync.
        let effective: HashMap<_, _> = team
            .iter()
            .chain(fallback.iter())
            .map(|member| (member.spec(), member.clone()))
            .collect();
        for member in &mut team {
            *member = effective[&member.spec()].clone();
        }
        Self {
            team,
            fallback,
            status: HashMap::new(),
            effort_notes: HashMap::new(),
            checks: None,
            readiness: HashMap::new(),
            pending_readiness: None,
            readiness_error: None,
            lookups: HashMap::new(),
        }
    }

    pub fn settings(&self) -> Value {
        let mut settings = runner::editing_settings(&self.team, self.fallback.as_ref());
        settings["profile"] = Value::from(STUDIO_PROFILE);
        settings
    }

    /// Keep the team for the next launch. False when the settings file cannot be written.
    pub fn save(&self) -> bool {
        runner::save_settings(&self.settings())
    }

    /// The draft and team fields Studio can validate before contacting the service.
    pub fn problems(&self, draft: &str) -> Vec<String> {
        let mut problems = Vec::new();
        if crate::preservation::is_blank(draft) {
            problems.push("Type, paste or open the text to improve.".into());
        }
        if self.team.is_empty() {
            problems.push("Add at least one helper.".into());
        }
        problems.extend(self.unique_members().iter().filter_map(Member::problem));
        problems
    }

    pub fn provider(&self, id: &str) -> Option<&ProviderReadiness> {
        self.readiness.get(id)
    }

    pub fn checking_readiness(&self) -> bool {
        self.pending_readiness.is_some()
    }

    pub fn refresh_readiness(&mut self, client: Client) {
        if self.checking_readiness() {
            return;
        }
        self.readiness_error = None;
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let _ = send.send(client.providers());
        });
        self.pending_readiness = Some(receive);
    }

    fn members_mut(&mut self) -> impl Iterator<Item = &mut Member> {
        self.team.iter_mut().chain(self.fallback.iter_mut())
    }

    fn known(&self, spec: &str) -> Option<&Member> {
        self.team
            .iter()
            .chain(self.fallback.iter())
            .rfind(|member| member.spec() == spec)
    }

    /// Unique writers, team first, then the backup when it is a different model.
    pub fn unique_members(&self) -> Vec<Member> {
        let mut seen = HashSet::new();
        self.team
            .iter()
            .chain(self.fallback.iter())
            .filter(|member| seen.insert(member.spec()))
            .cloned()
            .collect()
    }

    /// Add picked models to the team, or make the first the backup helper.
    pub fn add_models(&mut self, models: &[ModelInfo], backup: bool) {
        for model in models {
            self.update_model_reasoning(model);
            let member = self
                .known(&model.spec())
                .cloned()
                .unwrap_or_else(|| Member::from_model(model));
            if backup {
                self.set_fallback(Some(member));
                return;
            }
            self.team.push(member);
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index >= self.team.len() {
            return;
        }
        let spec = self.team.remove(index).spec();
        self.forget_if_unused(&spec);
    }

    pub fn set_fallback(&mut self, fallback: Option<Member>) {
        let previous = std::mem::replace(&mut self.fallback, fallback);
        if let Some(member) = self.fallback.clone() {
            let spec = member.spec();
            for copy in self.team.iter_mut().filter(|copy| copy.spec() == spec) {
                *copy = member.clone();
            }
        }
        if let Some(previous) = previous {
            self.forget_if_unused(&previous.spec());
        }
    }

    fn forget_if_unused(&mut self, spec: &str) {
        if self.known(spec).is_none() {
            self.status.remove(spec);
            self.effort_notes.remove(spec);
            self.lookups.remove(spec);
        }
    }

    /// Set a price from text such as `0.10, 0.50`, `free` or `skip`.
    pub fn set_price_text(&mut self, spec: &str, text: &str) -> Result<(), String> {
        let price = providers::parse_price(text).map_err(|_| {
            "Enter two prices of zero or more, like 0.10, 0.50, or the word free or skip."
                .to_owned()
        })?;
        self.set_price(spec, price);
        Ok(())
    }

    pub fn set_price(&mut self, spec: &str, (input, output, unmetered): PriceOverride) {
        let mut changed = false;
        for member in self.members_mut().filter(|member| member.spec() == spec) {
            let priced = member.with_price(input, output, unmetered);
            changed |= priced != *member;
            *member = priced;
        }
        if changed {
            self.status.remove(spec);
        }
    }

    pub fn set_effort(&mut self, spec: &str, effort: Option<ReasoningEffort>) {
        let mut changed = false;
        for member in self.members_mut().filter(|member| member.spec() == spec) {
            changed |= member.reasoning_effort != effort;
            member.reasoning_effort = effort;
        }
        if changed {
            self.status.remove(spec);
        }
    }

    pub fn update_model_reasoning(&mut self, model: &ModelInfo) -> bool {
        let Some(capabilities) = model.reasoning_capabilities.as_ref() else {
            return false;
        };
        let spec = model.spec();
        let mut changed = false;
        for member in self.members_mut().filter(|member| member.spec() == spec) {
            if member.reasoning_capabilities.as_ref() != Some(capabilities) {
                member.reasoning_capabilities = Some(capabilities.clone());
                changed = true;
            }
        }
        if changed {
            self.status.remove(&spec);
        }
        changed
    }

    /// Whether the provider can be asked which thinking levels a model has.
    pub fn effort_unknown(member: &Member) -> bool {
        matches!(
            member.provider.as_str(),
            providers::OPENROUTER | "opencode-go" | "ollama"
        ) && !member.reasoning_capabilities_known()
    }

    pub fn looking_up(&self, spec: &str) -> bool {
        self.lookups.contains_key(spec)
    }

    pub fn check_effort(&mut self, client: Client, member: &Member) {
        let spec = member.spec();
        let provider = member.provider.clone();
        let model = member.model.clone();
        let (send, reply) = mpsc::channel();
        thread::spawn(move || {
            let _ = send.send(client.reasoning(&provider, &model));
        });
        self.effort_notes.remove(&spec);
        self.lookups.insert(spec, reply);
    }

    pub fn testing(&self) -> bool {
        self.checks.is_some()
    }

    /// Ask the service to test each unique helper with limited concurrency.
    pub fn test_team(&mut self, client: &Client) {
        let members = self.unique_members();
        for member in &members {
            self.status.insert(member.spec(), TestStatus::Testing);
        }
        let workers = members.len().min(MAX_TEST_WORKERS);
        let queue = Arc::new(Mutex::new(members.into_iter()));
        let (send, receive) = mpsc::channel();
        for _ in 0..workers {
            let queue = Arc::clone(&queue);
            let send = send.clone();
            let client = client.clone();
            // A failed spawn leaves the queue available to the workers that did start.
            let _ = thread::Builder::new().spawn(move || {
                loop {
                    let member = queue.lock().expect("helper test queue").next();
                    let Some(member) = member else { break };
                    let status =
                        client
                            .test_helper(&member)
                            .unwrap_or_else(|error| HelperTest::Failed {
                                headline: "Could not test this helper.".into(),
                                detail: error.to_string(),
                            });
                    if send.send((member, status)).is_err() {
                        break;
                    }
                }
            });
        }
        self.checks = Some(receive);
    }

    /// Collect finished tests and lookups. True when something changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(result) = self.pending_readiness.as_ref().map(Receiver::try_recv) {
            match result {
                Err(TryRecvError::Empty) => {}
                result => {
                    self.pending_readiness = None;
                    changed = true;
                    self.readiness.clear();
                    match result {
                        Ok(Ok(status)) => {
                            self.readiness =
                                status.into_iter().map(|p| (p.id.clone(), p)).collect();
                        }
                        Ok(Err(ClientError::Http { message, .. })) => {
                            self.readiness_error = Some(message);
                        }
                        _ => {
                            self.readiness_error = Some(
                                "Could not check provider setup. Make sure the editing service is running, then check again."
                                    .into(),
                            );
                        }
                    }
                }
            }
        }
        while let Some(checks) = &self.checks {
            match checks.try_recv() {
                Ok((member, status)) => {
                    let spec = member.spec();
                    let still_wanted = self.status.get(&spec) == Some(&TestStatus::Testing)
                        && self.known(&spec) == Some(&member);
                    if still_wanted {
                        self.status.insert(spec, TestStatus::Finished(status));
                        changed = true;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.checks = None;
                    for status in self.status.values_mut() {
                        if *status == TestStatus::Testing {
                            *status = TestStatus::Finished(HelperTest::Skipped {
                                reason: "The test did not finish. Test your helpers again.".into(),
                            });
                        }
                    }
                    changed = true;
                }
            }
        }
        let finished: Vec<_> = self
            .lookups
            .iter()
            .filter_map(|(spec, reply)| match reply.try_recv() {
                Err(TryRecvError::Empty) => None,
                result => Some((spec.clone(), result)),
            })
            .collect();
        for (spec, result) in finished {
            self.lookups.remove(&spec);
            changed = true;
            let note = match result {
                Ok(Ok(Some(info))) => {
                    self.update_model_reasoning(&info);
                    let known = self
                        .known(&spec)
                        .is_some_and(|member| !member.reasoning_effort_options().is_empty());
                    (!known).then(|| "This model has no thinking levels to choose.".to_owned())
                }
                Ok(Ok(None)) => Some("The provider did not return this model.".into()),
                Ok(Err(error)) => Some(error.to_string()),
                Err(_) => Some("The lookup did not finish. Try again.".into()),
            };
            if let Some(note) = note {
                self.effort_notes.insert(spec, note);
            }
        }
        changed
    }

    pub fn busy(&self) -> bool {
        self.pending_readiness.is_some() || self.checks.is_some() || !self.lookups.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        net::TcpListener,
        sync::atomic::{AtomicUsize, Ordering},
        time::{Duration, Instant},
    };

    fn priced(spec: &str) -> Member {
        Member::from_spec(spec).with_price(Some(0.1), Some(0.2), false)
    }

    #[test]
    fn backup_edits_apply_to_every_copy_of_the_same_model() {
        let writer = priced("groq:writer");
        let settings = runner::editing_settings(&[writer.clone(), writer.clone()], None);
        let mut setup = Setup::new(&settings);
        setup.set_fallback(Some(writer.with_price(Some(1.0), Some(2.0), false)));
        assert!(setup.team.iter().all(|member| member.price_in == Some(1.0)));
        setup.set_price("groq:writer", (Some(0.0), Some(0.0), false));
        assert!(
            setup
                .team
                .iter()
                .chain(setup.fallback.iter())
                .all(|member| member.price_in == Some(0.0))
        );
        assert_eq!(setup.unique_members().len(), 1);
    }

    #[test]
    fn legacy_copies_use_the_effective_price_for_display_validation_and_testing() {
        let first = Member::from_spec("groq:writer");
        let last = priced("groq:writer");
        let settings = runner::editing_settings(&[first, last.clone()], None);
        let setup = Setup::new(&settings);

        assert_eq!(setup.team, vec![last.clone(), last.clone()]);
        assert!(setup.problems("A draft.").is_empty());
        assert_eq!(setup.unique_members(), vec![last.clone()]);
        assert_eq!(setup.known(&last.spec()), Some(&last));
    }

    #[test]
    fn a_failed_readiness_refresh_clears_the_previous_connection_result() {
        let settings = runner::editing_settings(&[], None);
        let mut setup = Setup::new(&settings);
        let provider = providers::OPENROUTER;
        setup.readiness.insert(
            provider.into(),
            ProviderReadiness {
                id: provider.into(),
                connection: "configured".into(),
                problem: None,
                sign_in_help: None,
            },
        );
        let (send, receive) = mpsc::channel();
        setup.pending_readiness = Some(receive);
        drop(send);

        assert!(setup.poll());
        assert!(!setup.checking_readiness());
        assert!(setup.provider(provider).is_none());
        assert!(setup.readiness_error.unwrap().contains("check again"));
    }

    #[test]
    fn an_interrupted_test_finishes_without_overwriting_completed_results() {
        let completed = priced("groq:completed");
        let interrupted = priced("groq:interrupted");
        let settings = runner::editing_settings(&[completed.clone(), interrupted.clone()], None);
        let mut setup = Setup::new(&settings);
        for member in [&completed, &interrupted] {
            setup.status.insert(member.spec(), TestStatus::Testing);
        }
        let (send, receive) = mpsc::channel();
        setup.checks = Some(receive);
        let passed = HelperTest::Passed {
            seconds: 0.2,
            words: 3,
        };
        send.send((completed.clone(), passed.clone())).unwrap();
        drop(send);

        assert!(setup.poll());
        assert!(!setup.testing());
        assert_eq!(
            setup.status[&completed.spec()],
            TestStatus::Finished(passed)
        );
        assert!(matches!(
            &setup.status[&interrupted.spec()],
            TestStatus::Finished(HelperTest::Skipped { reason }) if reason.contains("did not finish")
        ));
    }

    #[test]
    fn a_large_team_tests_every_helper_with_bounded_concurrency() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let (stop, stop_requested) = tokio::sync::oneshot::channel::<()>();
        let server = {
            let peak = Arc::clone(&peak);
            thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(async {
                        let app = axum::Router::new().route(
                            "/v1/helpers/test",
                            axum::routing::post(move || {
                                let active = Arc::clone(&active);
                                let peak = Arc::clone(&peak);
                                async move {
                                    let count = active.fetch_add(1, Ordering::Relaxed) + 1;
                                    peak.fetch_max(count, Ordering::Relaxed);
                                    tokio::time::sleep(Duration::from_millis(25)).await;
                                    active.fetch_sub(1, Ordering::Relaxed);
                                    axum::Json(HelperTest::Passed {
                                        seconds: 0.025,
                                        words: 3,
                                    })
                                }
                            }),
                        );
                        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                        axum::serve(listener, app)
                            .with_graceful_shutdown(async {
                                let _ = stop_requested.await;
                            })
                            .await
                            .unwrap();
                    });
            })
        };
        let members: Vec<_> = (0..MAX_TEST_WORKERS + 3)
            .map(|i| priced(&format!("groq:writer-{i}")))
            .collect();
        let mut setup = Setup::new(&runner::editing_settings(&members, None));
        let client = Client::new(&address, "fixture-token").unwrap();
        setup.test_team(&client);
        let deadline = Instant::now() + Duration::from_secs(5);
        while setup.testing() {
            assert!(Instant::now() < deadline, "the team test did not finish");
            setup.poll();
            thread::sleep(Duration::from_millis(2));
        }
        stop.send(()).unwrap();
        server.join().unwrap();

        assert_eq!(setup.status.len(), members.len());
        assert!(
            setup
                .status
                .values()
                .all(|status| matches!(status, TestStatus::Finished(HelperTest::Passed { .. })))
        );
        assert!((1..=MAX_TEST_WORKERS).contains(&peak.load(Ordering::Relaxed)));
    }

    #[test]
    fn changing_a_writer_clears_its_old_test() {
        let writer = priced("groq:writer");
        let settings = runner::editing_settings(std::slice::from_ref(&writer), None);
        let mut setup = Setup::new(&settings);
        setup.status.insert(
            writer.spec(),
            TestStatus::Finished(HelperTest::Passed {
                seconds: 0.2,
                words: 3,
            }),
        );
        setup.set_effort(&writer.spec(), Some(ReasoningEffort::High));
        assert!(!setup.status.contains_key(&writer.spec()));
        assert!(setup.set_price_text(&writer.spec(), "nonsense").is_err());
        setup.set_price_text(&writer.spec(), "skip").unwrap();
        assert!(setup.team[0].unmetered);
    }

    #[test]
    fn removing_the_last_copy_forgets_its_status() {
        let writer = priced("groq:writer");
        let settings = runner::editing_settings(std::slice::from_ref(&writer), None);
        let mut setup = Setup::new(&settings);
        setup.status.insert(writer.spec(), TestStatus::Testing);
        setup.remove(0);
        assert!(setup.status.is_empty());
        assert!(setup.team.is_empty());
    }

    #[test]
    fn problems_are_plain_and_list_the_missing_text_first() {
        let settings = runner::editing_settings(&[], None);
        let setup = Setup::new(&settings);
        let problems = setup.problems("  ");
        assert_eq!(problems[0], "Type, paste or open the text to improve.");
        assert!(problems.contains(&"Add at least one helper.".to_owned()));
        assert!(problems.iter().all(|problem| !problem.contains("Ctrl+N")));
    }

    #[test]
    fn settings_use_the_academic_profile_for_every_incoming_profile() {
        let writer = priced("groq:writer");
        let defaults = runner::editing_settings(std::slice::from_ref(&writer), None);
        for incoming in [json!("general"), json!("academic"), Value::Null] {
            let mut settings = defaults.clone();
            settings["profile"] = incoming;
            let setup = Setup::new(&settings);
            let settings = setup.settings();
            assert_eq!(settings["profile"], "academic");
            assert_eq!(settings["team"][0]["model"], "writer");
        }
    }
}
