//! The draft, the helper team and its connection tests: everything before a run starts.

use crate::{
    providers::{
        self, ChatGenerator, Member, ModelInfo, PriceOverride, ProviderError, ReasoningEffort,
    },
    runner,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Instant,
};

const TEST_PROMPT: &str = "CURRENT TEXT:\nIt is, truly, a robust and seamless tool.\n\nFOCUS FOR THIS ATTEMPT: Cut filler and stock words. Change nothing else.";

/// A helper's connection test.
#[derive(Clone, Debug, PartialEq)]
pub enum TestStatus {
    Testing,
    Passed(String),
    Failed { headline: String, detail: String },
    Skipped(String),
}

type Lookup = Receiver<Result<Option<ModelInfo>, ProviderError>>;

pub struct Setup {
    pub draft: String,
    pub profile: String,
    pub team: Vec<Member>,
    pub fallback: Option<Member>,
    pub status: HashMap<String, TestStatus>,
    /// Notes from a reasoning lookup, by writer spec.
    pub effort_notes: HashMap<String, String>,
    checks: Option<Receiver<(Member, TestStatus)>>,
    lookups: HashMap<String, Lookup>,
}

impl Setup {
    pub fn new(settings: &Value, text: &str) -> Self {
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
            draft: crate::normalize_newlines(text),
            profile: settings["profile"]
                .as_str()
                .filter(|profile| *profile == "academic")
                .unwrap_or("general")
                .to_owned(),
            team,
            fallback,
            status: HashMap::new(),
            effort_notes: HashMap::new(),
            checks: None,
            lookups: HashMap::new(),
        }
    }

    pub fn settings(&self) -> Value {
        let mut settings = runner::editing_settings(&self.team, self.fallback.as_ref());
        settings["profile"] = Value::from(self.profile.as_str());
        settings
    }

    /// Keep the team for the next launch. False when the settings file cannot be written.
    pub fn save(&self) -> bool {
        runner::save_settings(&self.settings())
    }

    /// What stops a run from starting, in plain words.
    pub fn problems(&self) -> Vec<String> {
        let mut problems: Vec<String> = runner::problems(&self.settings())
            .into_iter()
            .map(|problem| {
                if self.team.is_empty() && problem.starts_with("Add a writer") {
                    "Add at least one helper.".into()
                } else if let Some(detail) = problem.strip_prefix("Escalation writer:") {
                    format!("Backup helper:{detail}")
                } else if problem.starts_with("The Jev judge needs") {
                    let env = providers::provider(providers::OPENROUTER)
                        .map_or("OPENROUTER_API_KEY", |judge| judge.env_hint());
                    format!(
                        "The checker needs {env}. Set it in your terminal, then reopen the app from that terminal."
                    )
                } else {
                    problem
                }
            })
            .collect();
        if crate::preservation::is_blank(&self.draft) {
            problems.insert(0, "Type, paste or open the text to improve.".into());
        }
        problems
    }

    pub fn checker_ready() -> bool {
        providers::provider(providers::OPENROUTER).is_some_and(|judge| judge.key().is_some())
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

    pub fn check_effort(&mut self, member: &Member, refresh: bool) {
        let Some(provider) = providers::provider(&member.provider) else {
            return;
        };
        let spec = member.spec();
        let model = member.model.clone();
        let (send, reply) = mpsc::channel();
        thread::spawn(move || {
            let _ = send.send(providers::lookup_model_reasoning(
                provider.id,
                &model,
                refresh,
            ));
        });
        self.effort_notes.remove(&spec);
        self.lookups.insert(spec, reply);
    }

    pub fn testing(&self) -> bool {
        self.checks.is_some()
    }

    /// Ask each unique helper to edit one sentence, in parallel.
    pub fn test_team(&mut self) {
        let (send, receive) = mpsc::channel();
        for member in self.unique_members() {
            let spec = member.spec();
            let Some(provider) = providers::provider(&member.provider) else {
                continue;
            };
            if let Some(problem) = provider.setup_problem().or_else(|| member.call_problem()) {
                self.status.insert(spec, TestStatus::Skipped(problem));
                continue;
            }
            let key = provider.key().unwrap_or_default();
            self.status.insert(spec, TestStatus::Testing);
            let send = send.clone();
            thread::spawn(move || {
                let started = Instant::now();
                let answer = ChatGenerator::for_member(&member, &key, None, "general")
                    .and_then(|writer| writer.rewrite(TEST_PROMPT, 0.2, |_| {}));
                let status = match answer {
                    Ok(reply) => TestStatus::Passed(format!(
                        "Answered in {:.1} seconds with {}.",
                        started.elapsed().as_secs_f64(),
                        super::words::count(crate::preservation::word_count(&reply.text), "word")
                    )),
                    Err(error) => test_failure(&error, &key),
                };
                let _ = send.send((member, status));
            });
        }
        self.checks = Some(receive);
    }

    /// Collect finished tests and lookups. True when something changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Some(checks) = &self.checks {
            match checks.try_recv() {
                Ok((member, status)) => {
                    let spec = member.spec();
                    let still_wanted = self.status.get(&spec) == Some(&TestStatus::Testing)
                        && self.known(&spec) == Some(&member);
                    if still_wanted {
                        self.status.insert(spec, status);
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
        self.checks.is_some() || !self.lookups.is_empty()
    }
}

/// A failed test in plain words, with every known API key hidden.
pub fn test_failure(error: &ProviderError, key: &str) -> TestStatus {
    if error.name == "AuthenticationError" && error.status_code.is_none() {
        return TestStatus::Failed {
            headline: "Sign-in needed".into(),
            detail: error.message.clone(),
        };
    }
    if error.name == "TimeoutError" {
        return TestStatus::Failed {
            headline: "No answer in time".into(),
            detail: "The helper did not reply in 45 seconds. Try again.".into(),
        };
    }
    let mut secrets: Vec<_> = providers::PROVIDERS
        .iter()
        .filter_map(|provider| provider.key())
        .collect();
    secrets.push(key.into());
    secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    secrets.dedup();
    let mut reason = error.to_string();
    for secret in secrets.into_iter().filter(|secret| !secret.is_empty()) {
        reason = reason.replace(&secret, "[key hidden]");
    }
    let lower = reason.to_lowercase();
    let headline = match error.status_code {
        Some(401) => "Check the API key, then reopen the app.",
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
    TestStatus::Failed {
        headline: headline.into(),
        detail: reason,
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
        let mut setup = Setup::new(&settings, "Draft.");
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
        let mut setup = Setup::new(&settings, "Draft.");
        setup
            .status
            .insert(writer.spec(), TestStatus::Passed("ok".into()));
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
        let mut setup = Setup::new(&settings, "Draft.");
        setup.status.insert(writer.spec(), TestStatus::Testing);
        setup.remove(0);
        assert!(setup.status.is_empty());
        assert!(setup.team.is_empty());
    }

    #[test]
    fn problems_are_plain_and_list_the_missing_text_first() {
        let settings = runner::editing_settings(&[], None);
        let setup = Setup::new(&settings, "  ");
        let problems = setup.problems();
        assert_eq!(problems[0], "Type, paste or open the text to improve.");
        assert!(problems.contains(&"Add at least one helper.".to_owned()));
        assert!(problems.iter().all(|problem| !problem.contains("Ctrl+N")));
    }

    #[test]
    fn settings_keep_the_academic_profile_and_the_team() {
        let writer = priced("groq:writer");
        let mut settings = runner::editing_settings(std::slice::from_ref(&writer), None);
        settings["profile"] = json!("academic");
        let mut setup = Setup::new(&settings, "Draft.");
        assert_eq!(setup.settings()["profile"], "academic");
        setup.profile = "general".into();
        assert_eq!(setup.settings()["profile"], "general");
        assert_eq!(setup.settings()["team"][0]["model"], "writer");
    }

    #[test]
    fn failed_tests_hide_keys_and_give_guidance() {
        let error = ProviderError {
            status_code: Some(429),
            ..ProviderError::new("RateLimitError", "slow down secret-key-123")
        };
        let TestStatus::Failed { headline, detail } = test_failure(&error, "secret-key-123") else {
            panic!("expected a failure");
        };
        assert!(headline.contains("limited"));
        assert!(!detail.contains("secret-key-123"));
    }
}
