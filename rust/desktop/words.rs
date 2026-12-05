//! Plain-language names and explanations for everything the studio shows.

/// One entry of the Explain panel: what a thing is and why it matters.
pub struct Explanation {
    pub key: &'static str,
    pub title: &'static str,
    pub what: &'static str,
    pub why: &'static str,
}

const fn explain(
    key: &'static str,
    title: &'static str,
    what: &'static str,
    why: &'static str,
) -> Explanation {
    Explanation {
        key,
        title,
        what,
        why,
    }
}

/// The five stages come first, then the glossary terms.
pub const EXPLAIN: &[Explanation] = &[
    explain(
        "stage1",
        "Step 1 · Your text",
        "Paste or open the text you want to improve. Highlights mark phrases the checks are likely to flag.",
        "Seeing the problems first helps you judge the result later.",
    ),
    explain(
        "stage2",
        "Step 2 · Your helpers",
        "Helpers are AI models that suggest rewrites. Choose which models to use, then check their prices and thinking levels.",
        "Studio saves your team as you work. You can test that each helper responds before you start.",
    ),
    explain(
        "stage3",
        "Step 3 · Watch it work",
        "Helpers rewrite one part at a time. Every attempt passes through safety checks, a meaning check and scoring.",
        "Nothing is accepted on trust: an attempt that changes your meaning is thrown away.",
    ),
    explain(
        "stage4",
        "Step 4 · Final check",
        "When every part passes, the whole text is put back together and checked again from scratch.",
        "Two parts can pass alone but clash together, for example by starting the same way.",
    ),
    explain(
        "stage5",
        "Step 5 · Your result",
        "Compare before and after, see what was removed, and copy or save the result.",
        "You always get the best version that kept your meaning, even when you stop early.",
    ),
    explain(
        "helper",
        "Helper",
        "An AI model that proposes a rewritten version of one part of your text. Helpers never decide anything.",
        "Keeping writing and judging separate stops a model from approving its own work.",
    ),
    explain(
        "checker",
        "Checker",
        "A separate AI, TypeSafe Jev, that answers precise questions about the text, such as “Does this use buzzwords?”, with a confidence from 0 to 1. It needs an OpenRouter key.",
        "Its answers become pass or fail through fixed rules, not through another prompt.",
    ),
    explain(
        "check",
        "Check",
        "One question about your writing, like “No buzzwords” or “Gets to the point”. The standard set has 31.",
        "A text passes only when every check passes. A good average is not enough.",
    ),
    explain(
        "passline",
        "Pass line",
        "The lowest score a check accepts. The dark tick on each bar is its pass line.",
        "Bars that reach past the tick pass. Scores close to the line are checked again so one shaky reading cannot decide.",
    ),
    explain(
        "part",
        "Part",
        "Your text is split at paragraph breaks into parts of about 220 words. Each part is worked on separately.",
        "Small pieces get precise edits instead of a full rewrite.",
    ),
    explain(
        "protected",
        "Protected text",
        "Code, quotes, citations, links, numbers and headings. They must come back exactly as they were.",
        "A part made only of protected text is never sent to a helper.",
    ),
    explain(
        "round",
        "Round",
        "One batch of attempts: the helpers try every unfinished part.",
        "Rounds repeat until every part passes or you stop.",
    ),
    explain(
        "attempt",
        "Attempt",
        "One helper's rewrite of one part. It moves through the pipeline and stops at the first check it fails.",
        "Most attempts fail somewhere. That is normal and cheap.",
    ),
    explain(
        "pipeline",
        "The attempt pipeline",
        "Write → Safety check (numbers, code and wording that must stay) → Meaning check (same claims, both ways) → Scoring (every check).",
        "Cheap checks run first, so bad attempts cost almost nothing.",
    ),
    explain(
        "story",
        "Live story",
        "Every attempt, told in plain words as it happens: who tried what, where it stopped, and why.",
        "Shows why a run is slow or stuck without reading logs.",
    ),
    explain(
        "cost",
        "Cost",
        "Metered helpers charge per million tokens (about 750,000 words) read and written. The checker charges per call. The app adds up every call it can price.",
        "You can stop at any time and keep the best version so far.",
    ),
    explain(
        "effort",
        "Thinking effort",
        "Some models can think before they answer. More thinking can give better edits but uses more tokens and time.",
        "Default leaves the choice to the provider.",
    ),
    explain(
        "backup",
        "Backup helper",
        "An optional model that edits one sentence at a time after a part goes two rounds without progress.",
        "It runs only when a part is stuck, so you can save a more expensive model for those edits.",
    ),
    explain(
        "best",
        "Best version",
        "For each part, the attempt with the fewest failing checks that still kept your meaning.",
        "The final text is built from these.",
    ),
    explain(
        "folder",
        "Run folder",
        "Every run keeps a folder with your input, each attempt, the scores and a report.",
        "You can always see exactly what happened and why.",
    ),
];

pub fn explanation(key: &str) -> Option<&'static Explanation> {
    EXPLAIN.iter().find(|entry| entry.key == key)
}

pub const STAGE_KEYS: [&str; 5] = ["stage1", "stage2", "stage3", "stage4", "stage5"];
pub const STAGE_NAMES: [&str; 5] = [
    "Your text",
    "Your helpers",
    "Watch it work",
    "Final check",
    "Your result",
];

/// The tour presents one topic at a time.
pub const TOUR: &[(&str, &str)] = &[
    (
        "Your journey",
        "These five steps take you from pasting text to keeping the result. The journey shows what is current or done. Choose any step you have reached.",
    ),
    (
        "Explain this",
        "Choose an information button (ⓘ) to open a definition. The glossary lists the terms and keyboard shortcuts.",
    ),
    (
        "Your workspace",
        "The main area changes with each step. It always shows the step you are on.",
    ),
    (
        "Live story",
        "While the helpers work, each attempt is told here as a short story: who tried what, and what happened.",
    ),
    (
        "Need anything?",
        "Find an action (⌘K) searches the command list. Search for “Take the tour” to restart it at any time.",
    ),
];

/// A check's plain name and what it looks for.
pub fn plain_check(id: &str) -> Option<(&'static str, &'static str)> {
    Some(match id {
        "rule_of_three" => (
            "No padded lists of three",
            "Lists like “fast, simple, and powerful” where one or two words would do.",
        ),
        "list_overuse" => (
            "Reasoning kept as sentences",
            "Connected ideas are not chopped into bullet points.",
        ),
        "paragraph_uniformity" => (
            "Paragraphs not cookie-cutter",
            "Paragraphs do not all follow the same template.",
        ),
        "opener_repetition" => (
            "Varied sentence starts",
            "Sentences do not keep opening the same way.",
        ),
        "bold_leadin" => (
            "No decorative bold labels",
            "No “Key point:” in bold before every paragraph.",
        ),
        "bold_emphasis" => ("Bold used sparingly", "Bold only where it truly helps."),
        "heading_style" => (
            "Plain, fitting headings",
            "Headings are simple and sized to the text.",
        ),
        "format_mismatch" => (
            "Layout fits the kind of text",
            "An email reads like an email, not a slide deck.",
        ),
        "stock" => (
            "No buzzwords",
            "Words like “seamless”, “robust” or “landscape” replaced by specific ones.",
        ),
        "plain" => (
            "Plain, precise words",
            "Simple words where fancy ones add nothing.",
        ),
        "copula_avoid" => (
            "Simple “is” and “has”",
            "Says “is” instead of “serves as” or “stands as”.",
        ),
        "participle" => (
            "No empty trailing phrases",
            "No “…, highlighting its importance” tacked on the end.",
        ),
        "both_sides" => (
            "No fake balance",
            "Does not add “on the other hand” when there is no other hand.",
        ),
        "challenges_formula" => (
            "No “challenges remain, but…” formula",
            "Skips the stock “despite challenges, the future is bright”.",
        ),
        "enumeration_scaffold" => (
            "No “firstly… secondly…” scaffolding",
            "Points made directly, without numbered frames.",
        ),
        "transition_overuse" => (
            "Transitions with a purpose",
            "Fewer “Moreover”, “Furthermore” and “Ultimately”.",
        ),
        "urgency_frame" => (
            "No manufactured urgency",
            "No “in today's fast-paced world, it has never been more important”.",
        ),
        "reader_address" => (
            "No scripted “you” talk",
            "No “Have you ever wondered…?” openers.",
        ),
        "positive_skew" => (
            "Balanced, not salesy",
            "Problems are not glossed over with cheerfulness.",
        ),
        "generic_content" => (
            "No filler statements",
            "Every sentence says something a reader could check.",
        ),
        "chatbot" => (
            "No chatbot leftovers",
            "No “Certainly! Here is…” or “I hope this helps”.",
        ),
        "ai_disclosure" => ("No AI disclaimers", "No “As an AI language model…”."),
        "meta" => (
            "No pointless signposting",
            "No “It's important to note that…”.",
        ),
        "throat" => (
            "Gets to the point",
            "Starts with the point, not with scene-setting.",
        ),
        "closer" => ("Useful ending", "Ends on substance, not an upbeat moral."),
        "section_summary" => (
            "No needless recaps",
            "No “In summary…” repeating what was just said.",
        ),
        "paragraph_wrapup" => (
            "No wrap-up lines",
            "Paragraphs do not end with a tidy moral.",
        ),
        "puffery" => (
            "No overblown claims",
            "No “revolutionary” or “game-changing” without proof.",
        ),
        "pep" => (
            "Calm, fitting tone",
            "No forced excitement or exclamation marks.",
        ),
        "voice" => ("Consistent voice", "Sounds like one person wrote it."),
        "faithful" => (
            "Meaning kept",
            "Every fact, number, condition and source from your text is still there.",
        ),
        _ => return None,
    })
}

/// A check's display name, falling back to the policy's own label.
pub fn check_name(id: &str, label: &str) -> String {
    plain_check(id).map_or_else(
        || {
            let mut chars = label.chars();
            chars.next().map_or_else(
                || id.replace('_', " "),
                |first| first.to_uppercase().chain(chars).collect(),
            )
        },
        |(name, _)| name.to_owned(),
    )
}

pub fn plain_group(group: &str) -> &'static str {
    match group {
        "structure" => "Structure",
        "format" => "Formatting",
        "lexical" => "Word choice",
        "rhetoric" => "Tone and argument",
        "style" => "Style",
        "meaning" => "Meaning",
        _ => "Other checks",
    }
}

/// What an attempt was asked to do, from the engine's short focus label.
pub fn plain_focus(label: &str) -> String {
    match label {
        "worst one" => "fix the single worst problem".into(),
        "all small" => "make small fixes everywhere".into(),
        "clarify" => "untangle a confusing sentence".into(),
        "cut filler" => "cut filler words".into(),
        "plain words" => "use plainer words".into(),
        "open directly" => "get to the point sooner".into(),
        "close plainly" => "end plainly".into(),
        "voice" => "keep one consistent voice".into(),
        "restore" => "put back lost meaning".into(),
        "crossover" => "combine two good versions".into(),
        "contrast" => "try a fresh angle".into(),
        "" => "improve the text".into(),
        other => other.into(),
    }
}

/// Where an in-flight attempt is, from the engine's status.
pub fn plain_status(status: &str) -> &'static str {
    match status {
        "queued" => "waiting for its turn",
        "generating" => "writing a new version",
        "checking" => "checking that numbers, code and protected wording are untouched",
        "repairing" => "repairing a small slip",
        "faithful?" => "checking that the meaning is the same",
        "scoring" => "scoring every check",
        _ => "working",
    }
}

/// The run's outcome as a headline and an explanation.
pub fn outcome_words(code: &str, status: &str) -> (&'static str, &'static str) {
    match (code, status) {
        (_, "error") => (
            "The run stopped with a problem",
            "See the error below for what happened. Review the returned text before using it.",
        ),
        ("PASS", _) => (
            "Passed: every check, meaning kept",
            "Every check passed on the whole text, nothing protected changed, and the checker confirmed the meaning matches your original.",
        ),
        ("NO_EDITABLE_CONTENT", _) => (
            "Nothing to edit",
            "Every part of this text is protected (code, quotes, links, numbers or headings), so it was kept exactly as it was.",
        ),
        ("FAIL", _) => (
            "The text did not pass final verification",
            "The run returned the text shown below. Open Technical detail to see what failed.",
        ),
        (_, "stopped") => (
            "The run stopped before verification passed",
            "You can review the returned text and run again from here.",
        ),
        _ => (
            "Finished without a verified pass",
            "Review the returned text and the recorded outcome before using it.",
        ),
    }
}

/// The billing words for a helper's price.
pub fn billing_words(billing: &str) -> &'static str {
    match billing {
        "flat" => "Included in your subscription plan",
        "external" => "Charged by the command-line tool's own account",
        "local" => "Runs on this computer, no charge",
        "reported" => "The provider reports the cost of each call",
        "unmetered" => "Cost left out of the estimate",
        "tokens" => "Charged per token",
        _ => "Price needed before a run",
    }
}

/// A count with its noun: "1 word", "3 words".
pub fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// A shortcut as this platform writes it: ⌘ on macOS, Ctrl elsewhere.
pub fn keys(shortcut: &str) -> String {
    keys_for(shortcut, cfg!(target_os = "macos"))
}

fn keys_for(shortcut: &str, mac: bool) -> String {
    if mac {
        return shortcut.to_owned();
    }
    shortcut
        .replace('⌘', "Ctrl+")
        .replace('⇧', "Shift+")
        .replace('↩', "Enter")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_check_has_a_plain_name() {
        for param in crate::battery::installed() {
            assert!(
                plain_check(&param.id).is_some(),
                "{} has no plain name",
                param.id
            );
        }
    }

    #[test]
    fn unknown_checks_fall_back_to_their_label() {
        assert_eq!(check_name("custom", "custom label"), "Custom label");
        assert_eq!(check_name("no_label", ""), "no label");
    }

    #[test]
    fn tour_and_stage_keys_are_explained() {
        assert!(
            TOUR.iter()
                .all(|(title, body)| !title.is_empty() && !body.is_empty())
        );
        for key in STAGE_KEYS {
            assert!(explanation(key).is_some());
        }
    }

    #[test]
    fn shortcuts_follow_the_platform() {
        assert_eq!(keys_for("⌘⇧C", true), "⌘⇧C");
        assert_eq!(keys_for("⌘⇧C", false), "Ctrl+Shift+C");
        assert_eq!(keys_for("⌘↩", false), "Ctrl+Enter");
        assert_eq!(keys_for("F1", false), "F1");
        assert_eq!(count(1, "word"), "1 word");
        assert_eq!(count(0, "word"), "0 words");
    }
}
