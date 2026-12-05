//! The draft, the helper team and its connection tests: everything before a run starts.

use crate::{
    api::{Client, ClientError, HelperTest, ProviderReadiness},
    providers::{self, Member, ModelInfo, PriceOverride, ReasoningEffort},
    runner,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver, TryRecvError},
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
        if let Some(member) = &fallback {
            let spec = member.spec();
            for copy in team.iter_mut().filter(|copy| copy.spec() == spec) {
                *copy = member.clone();
            }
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

    pub fn refresh_readiness(&mut self, client: Client) {
        if self.pending_readiness.is_some() {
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

    /// Ask the service to test each unique helper in parallel.
    pub fn test_team(&mut self, client: &Client) {
        let (send, receive) = mpsc::channel();
        for member in self.unique_members() {
            self.status.insert(member.spec(), TestStatus::Testing);
            let send = send.clone();
            let client = client.clone();
            thread::spawn(move || {
                let status =
                    client
                        .test_helper(&member)
                        .unwrap_or_else(|error| HelperTest::Failed {
                            headline: "Could not test this helper.".into(),
                            detail: error.to_string(),
                        });
                let _ = send.send((member, status));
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
                    match result {
                        Ok(Ok(status)) => {
                            self.readiness =
                                status.into_iter().map(|p| (p.id.clone(), p)).collect();
                        }
                        Ok(Err(ClientError::Transport(_) | ClientError::InvalidResponse(_))) => {
                            self.readiness_error = Some(
                                "Could not check helper connections. Copy your draft before reopening Studio."
                                    .into(),
                            );
                        }
                        Ok(Err(error)) => {
                            self.readiness_error = Some(format!(
                                "{error} Copy your draft before reopening Studio with the corrected settings."
                            ));
                        }
                        Err(_) => {
                            self.readiness_error =
                                Some("Could not check helper connections. Select Test my helpers to try again.".into())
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
