//! Console report printed after leaving the terminal app.

use super::policy::{ParameterScore, Scorecard, valid_score};
use super::terminal::width;
use crate::{engine::Snapshot, observe::wrap_terminal, preservation::word_count};
use std::{
    env,
    io::{self, IsTerminal, Write},
    sync::LazyLock,
};

struct Console {
    width: usize,
    styles: bool,
    color: bool,
    truecolor: bool,
}

impl Console {
    fn new() -> Self {
        let stdout = io::stdout();
        let width = env::var("COLUMNS")
            .ok()
            .and_then(|text| text.parse::<usize>().ok())
            .filter(|&n| n > 0)
            .or_else(|| {
                crossterm::terminal::size()
                    .ok()
                    .map(|(columns, _)| usize::from(columns))
            })
            .unwrap_or(80)
            .max(1);
        let term = env::var("TERM").unwrap_or_default();
        let force = env::var("FORCE_COLOR").is_ok_and(|value| !value.is_empty() && value != "0");
        let styles = (stdout.is_terminal() || force) && term != "dumb" && term != "unknown";
        let color = styles && !env::var("NO_COLOR").is_ok_and(|value| !value.is_empty());
        let truecolor = env::var("COLORTERM")
            .is_ok_and(|value| matches!(value.as_str(), "truecolor" | "24bit"));
        Self {
            width,
            styles,
            color,
            truecolor,
        }
    }

    fn styled(&self, text: &str, modifiers: &str, ink: &str) -> String {
        if text.is_empty() || !self.styles {
            return text.into();
        }
        let ink = if self.color { ink } else { "" };
        if modifiers.is_empty() && ink.is_empty() {
            return text.into();
        }
        let separator = if modifiers.is_empty() || ink.is_empty() {
            ""
        } else {
            ";"
        };
        format!("\x1b[{modifiers}{separator}{ink}m{text}\x1b[0m")
    }

    fn panel(&self, out: &mut String, title: &str, content: &str, border: &str, ink: &str) {
        let w = self.width.max(2);
        let middle = title.chars().take(w.saturating_sub(6)).collect::<String>();
        let label = format!(" {middle} ");
        let remaining = w.saturating_sub(4 + width(&label));
        let half = remaining / 2;
        if w >= 6 {
            out.push_str(&self.styled("╭─", "", border));
            out.push_str(&self.styled(&"─".repeat(half), "", border));
            out.push_str(&self.styled(&label, "", border));
            out.push_str(&self.styled(&"─".repeat(remaining - half), "", border));
            out.push_str(&self.styled("─╮", "", border));
        } else {
            out.push_str(&self.styled(&format!("╭{}╮", "─".repeat(w - 2)), "", border));
        }
        out.push('\n');
        let inner = w.saturating_sub(4);
        for line in wrap_terminal(content, inner) {
            let used = width(&line).min(inner);
            out.push_str(&self.styled("│", "", border));
            if inner > 0 {
                out.push(' ');
                out.push_str(&self.styled(&line, "1", ink));
                out.push_str(&" ".repeat(inner - used));
                out.push(' ');
            }
            out.push_str(&self.styled("│", "", border));
            out.push('\n');
        }
        out.push_str(&self.styled(&format!("╰{}╯", "─".repeat(w - 2)), "", border));
        out.push('\n');
    }

    fn lines(&self, out: &mut String, text: &str, style: &str) {
        for line in wrap_terminal(text, self.width) {
            out.push_str(&self.styled(&line, style, ""));
            out.push('\n');
        }
    }

    fn highlight(&self, out: &mut String, text: &str) {
        static HIGHLIGHTS: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?<time>[0-9]{2}:[0-9]{2})|(?<number>[+-]?[0-9]+(?:\.[0-9]+)?)")
                .expect("valid console highlights")
        });
        for line in wrap_terminal(text, self.width) {
            let mut last = 0;
            for found in HIGHLIGHTS.captures_iter(&line) {
                let matched = found.get(0).expect("matched range");
                out.push_str(&line[last..matched.start()]);
                let ink = if found.name("time").is_some() {
                    "92"
                } else {
                    "36"
                };
                out.push_str(&self.styled(matched.as_str(), "1", ink));
                last = matched.end();
            }
            out.push_str(&line[last..]);
            out.push('\n');
        }
    }

    fn low_scores(&self, output: &mut String, low: &[(ParameterScore<'_>, Option<f64>)]) {
        let headings = ["score", "needs", "best any candidate", "parameter"];
        let mut data = vec![headings.map(str::to_owned)];
        for &(row, best) in low {
            let param = row.parameter;
            data.push([
                row.value
                    .map_or_else(|| "missing/invalid".into(), |n| format!("{n:.2}")),
                format!("{:.2}", param.floor),
                best.map_or_else(|| "—".into(), |n| format!("{n:.2}")),
                param.question.to_owned(),
            ]);
        }
        let natural: [usize; 4] =
            std::array::from_fn(|i| data.iter().map(|row| width(&row[i])).max().unwrap_or(1));
        let mut widths = natural;
        let used = 2 + 8 + widths.iter().sum::<usize>();
        if used > self.width {
            widths[3] = widths[3].saturating_sub(used - self.width);
        }
        for i in [2, 0, 1, 3] {
            let excess = (2 + 8 + widths.iter().sum::<usize>()).saturating_sub(self.width);
            widths[i] = widths[i].saturating_sub(excess).max(1);
        }
        let table_w = 2 + 8 + widths.iter().sum::<usize>();
        let label = "below floor or unresolved";
        let left = table_w.saturating_sub(label.len()) / 2;
        let label = format!(
            "{}{label}{}",
            " ".repeat(left),
            " ".repeat(table_w.saturating_sub(label.len() + left))
        );
        output.push_str(&self.styled(&label, "3", ""));
        output.push('\n');
        output.push_str(&" ".repeat(table_w));
        output.push('\n');
        for (index, row) in data.iter().enumerate() {
            let lines: Vec<Vec<String>> = row
                .iter()
                .zip(widths)
                .map(|(cell, w)| wrap_terminal(cell, w))
                .collect();
            let count = lines.iter().map(Vec::len).max().unwrap_or(1);
            let mods = if index == 0 { "1" } else { "" };
            for i in 0..count {
                output.push(' ');
                for (j, column) in lines.iter().enumerate() {
                    let text = column.get(i).map_or("", String::as_str);
                    let pad = " ".repeat(widths[j].saturating_sub(width(text)));
                    let text = if j < 2 {
                        format!("{pad}{text}")
                    } else {
                        format!("{text}{pad}")
                    };
                    output.push_str(&self.styled(" ", mods, ""));
                    output.push_str(&self.styled(&text, mods, ""));
                    output.push_str(&self.styled(" ", mods, ""));
                }
                output.push_str(" \n");
            }
            if index == 0 {
                output.push_str(&format!(" {} \n", "─".repeat(table_w - 2)));
            }
        }
        output.push_str(&" ".repeat(table_w));
        output.push('\n');
    }
}

pub fn print(st: &Snapshot, out_dir: &std::path::Path) {
    let out = render(st, out_dir, Console::new());
    let _ = io::stdout().lock().write_all(out.as_bytes());
}

fn render(st: &Snapshot, out_dir: &std::path::Path, console: Console) -> String {
    let mut out = String::new();
    let accent = if console.truecolor {
        "38;2;229;81;186"
    } else {
        "38;5;169"
    };
    let outcome = if st.outcome.is_empty() {
        &st.status
    } else {
        &st.outcome
    };
    console.panel(
        &mut out,
        "deslopify",
        outcome,
        accent,
        if st.success { "32" } else { "33" },
    );
    let title = format!(
        "result · {} → {} words",
        word_count(&st.source_text),
        word_count(&st.text)
    );
    console.panel(&mut out, &title, &st.text, "36", "");
    let card = Scorecard::document(st);
    let (passing, total) = card.pass_count();
    let mean = card
        .diagnostic_mean()
        .map_or_else(|| "unavailable".into(), |mean| format!("{mean:.3}"));
    let overview = format!(
        "{} · {passing}/{total} mandatory parameters pass · diagnostic mean {mean} · rounds {} · {} · ${:.4}",
        st.outcome_code,
        st.iteration,
        super::dashboard::mmss(st.elapsed),
        st.cost_jev + st.cost_gen
    );
    console.highlight(&mut out, &overview);
    let mut low: Vec<_> = card
        .rows
        .into_iter()
        .filter(|row| !row.passes())
        .map(|row| {
            (
                row,
                st.best_seen
                    .get(row.parameter.id)
                    .copied()
                    .filter(valid_score),
            )
        })
        .collect();
    if !low.is_empty() {
        low.sort_by(|(a, _), (b, _)| a.by_margin(b));
        console.low_scores(&mut out, &low);
    }
    if st
        .final_validation
        .as_object()
        .is_some_and(|value| !value.is_empty())
    {
        let state = st.final_validation["status"]
            .as_str()
            .unwrap_or(&st.outcome_code);
        console.lines(&mut out, &format!("Final document validation: {state}. The mean is diagnostic and cannot establish approval."), "2");
    }
    if st
        .evaluation_metadata
        .as_object()
        .is_some_and(|value| !value.is_empty())
    {
        let evidence = st.evaluation_metadata["calibration"].as_object();
        let calibration = if evidence.is_some_and(|map| {
            !map.is_empty() && map.values().all(|evidence| evidence["matches"] == true)
        }) {
            "validated for this scoring configuration"
        } else {
            "provisional or unmatched scoring configuration"
        };
        console.lines(
            &mut out,
            &format!("Threshold calibration: {calibration}."),
            "2",
        );
    }
    console.lines(
        &mut out,
        &format!("report: {}", out_dir.join("report.md").display()),
        "2",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_orders_missing_and_invalid_scores_before_measured_failures() {
        let mut st = super::super::policy::custom_snapshot();
        st.evaluation_metadata["parameters"] = serde_json::json!([
            {"id":"low", "label":"Low", "q":"Measured failure", "threshold":0.7},
            {"id":"absent", "label":"Absent", "q":"Missing score", "threshold":0.1},
            {"id":"bad", "label":"Bad", "q":"Invalid score", "threshold":0.3},
            {"id":"equal", "label":"Equal", "q":"At floor", "threshold":0.0}
        ]);
        st.scores.extend([
            ("low".into(), 0.4),
            ("bad".into(), f64::NAN),
            ("equal".into(), 0.0),
        ]);
        let shown = render(
            &st,
            std::path::Path::new("run"),
            Console {
                width: 150,
                styles: false,
                color: false,
                truecolor: false,
            },
        );
        assert!(shown.contains("1/4 mandatory parameters pass"));
        assert!(shown.contains("diagnostic mean unavailable"));
        let missing = shown.find("Missing score").unwrap();
        let invalid = shown.find("Invalid score").unwrap();
        let low = shown.find("Measured failure").unwrap();
        assert!(missing < invalid && invalid < low);
        assert!(!shown.contains("At floor"));
    }

    #[test]
    fn custom_policy_controls_summary_pass_count_and_failure_question() {
        let st = super::super::policy::custom_snapshot();
        let console = Console {
            width: 150,
            styles: false,
            color: false,
            truecolor: false,
        };
        let shown = render(&st, std::path::Path::new("run"), console);
        assert!(shown.contains("30/31 mandatory parameters pass"), "{shown}");
        assert!(
            shown.contains("Synthetic custom question about the opener."),
            "{shown}"
        );
        assert!(shown.contains("0.96"), "{shown}");
    }
}
