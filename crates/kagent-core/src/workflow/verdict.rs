//! What a reviewer must return (workflows.md sections 3.3 and 27.3): its findings and three axes, never a verdict. The JSON is read into
//! the reviewer's own types: the engine's fields of a finding (`id`, `answer`, `held` ...) cannot be set by a reviewer.

use serde::{Deserialize, Serialize};

use super::findings::{Evidence, FindingBy};
use super::model::{Finding, Severity};
use super::plan::json_block;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Low,
    Medium,
    High,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Axis {
    pub level: Level,
    pub why: String,
}

/// The reviewer's levels of risk, impact and attention, each with a concrete why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Axes {
    pub risk: Axis,
    pub impact: Axis,
    pub attention: Axis,
}

impl Axes {
    pub fn named(&self) -> [(&'static str, &Axis); 3] {
        [("risk", &self.risk), ("impact", &self.impact), ("attention", &self.attention)]
    }
}

/// What a reviewer may write of a finding.
#[derive(Deserialize)]
struct RawFinding {
    severity: Severity,
    #[serde(default)]
    file: String,
    #[serde(default)]
    line: u32,
    #[serde(default)]
    what: String,
    #[serde(default)]
    why: String,
    #[serde(default)]
    repeats: Option<String>,
    #[serde(default)]
    evidence: Option<Evidence>,
}

/// A `verdict` key is not read (unknown keys are ignored): the verdict is the engine's.
#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    axes: Option<serde_json::Value>,
    #[serde(default)]
    findings: Vec<RawFinding>,
}

/// A review as the engine keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub axes: Axes,
    pub findings: Vec<Finding>,
}

/// Words that name nothing in the diff: a `why` made only of them is refused.
const VAGUE: [&str; 13] = ["looks fine", "looks good", "lgtm", "no issues", "all good", "seems fine", "nothing to report", "fine", "ok", "okay", "n/a", "none", "good"];

fn vague(why: &str) -> bool {
    let w = why.trim().trim_end_matches(['.', '!']).trim().to_lowercase();
    w.chars().count() < 12 || VAGUE.contains(&w.as_str())
}

fn axes(v: Option<serde_json::Value>) -> Result<Axes, String> {
    let Some(v) = v else { return Err("the json block has no `axes` (risk, impact, attention: each a level low, medium or high and a why that names a behaviour in the diff)".into()) };
    let axes: Axes = serde_json::from_value(v).map_err(|e| format!("`axes` needs risk, impact and attention, each {{\"level\": \"low\" | \"medium\" | \"high\", \"why\": \"...\"}}: {e}"))?;
    for (name, a) in axes.named() {
        if vague(&a.why) {
            return Err(format!("the why of `{name}` names nothing in the diff (\"{}\"): say which behaviour, file or function and why", a.why.trim()));
        }
    }
    Ok(axes)
}

/// The review in `text`. `Err` says what to put right.
pub fn parse(text: &str) -> Result<Review, String> {
    let Some(block) = json_block(text) else {
        return Err("there is no fenced ```json block in your last message".into());
    };
    let raw: Raw = serde_json::from_str(&block).map_err(|e| format!("the json block is not a review ({{\"axes\": {{...}}, \"findings\": [...]}}): {e}"))?;
    if raw.findings.iter().any(|f| f.what.trim().is_empty()) {
        return Err("every finding needs `what`".into());
    }
    let axes = axes(raw.axes)?;
    let findings = raw
        .findings
        .into_iter()
        .map(|f| Finding {
            severity: f.severity,
            repeats: f.repeats.map(|r| r.trim().to_ascii_lowercase()).filter(|r| !r.is_empty()),
            evidence: f.evidence.filter(|e| e.check.is_some() || e.call.is_some()),
            by: FindingBy::Reviewer,
            ..Finding::engine(f.file, f.line, f.what, f.why)
        })
        .collect();
    Ok(Review { axes, findings })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AXES: &str = "\"axes\":{\"risk\":{\"level\":\"low\",\"why\":\"only the /health route changes\"},\"impact\":{\"level\":\"medium\",\"why\":\"the parser now refuses empty names\"},\"attention\":{\"level\":\"high\",\"why\":\"the retry loop in client.rs has no limit\"}}";

    fn block(json: &str) -> String {
        format!("review done\n```json\n{json}\n```")
    }

    #[test]
    fn findings_and_axes_and_no_verdict() {
        let r = parse(&block(&format!("{{{AXES},\"findings\":[]}}"))).unwrap();
        assert_eq!((r.findings.len(), r.axes.attention.level), (0, Level::High));
        let r = parse(&block(&format!("{{\"verdict\":\"pass\",{AXES},\"findings\":[{{\"severity\":\"must\",\"file\":\"a.rs\",\"line\":3,\"what\":\"w\",\"why\":\"y\",\"repeats\":\" F2 \",\"evidence\":{{\"check\":\"unit\"}}}},{{\"severity\":\"should\",\"what\":\"s\"}}]}}"))).unwrap();
        assert_eq!((r.findings.len(), r.findings[0].line, r.findings[0].repeats.as_deref(), r.findings[0].by), (2, 3, Some("f2"), FindingBy::Reviewer));
        assert_eq!(r.findings[0].evidence.as_ref().and_then(|e| e.check.as_deref()), Some("unit"));
    }

    #[test]
    fn a_reviewer_cannot_set_the_engines_fields() {
        let r = parse(&block(&format!("{{{AXES},\"findings\":[{{\"severity\":\"must\",\"what\":\"w\",\"id\":\"f1\",\"answer\":{{\"kind\":\"declined\",\"why\":\"x\",\"round\":1}},\"held\":\"no\",\"by\":\"engine\"}}]}}"))).unwrap();
        let f = &r.findings[0];
        assert!(f.id.is_empty() && f.answer.is_none() && f.held.is_none() && f.by == FindingBy::Reviewer, "{f:?}");
    }

    #[test]
    fn each_malformed_review_says_why() {
        assert!(parse("pass").unwrap_err().contains("no fenced"));
        assert!(parse(&block("{\"findings\":[]}")).unwrap_err().contains("no `axes`"));
        assert!(parse(&block("{\"axes\":{\"risk\":{\"level\":\"low\",\"why\":\"only the route changes\"}},\"findings\":[]}")).unwrap_err().contains("needs risk, impact and attention"));
        let vague = AXES.replace("the retry loop in client.rs has no limit", "Looks fine.");
        assert!(parse(&block(&format!("{{{vague},\"findings\":[]}}"))).unwrap_err().contains("the why of `attention` names nothing"));
        assert!(parse(&block(&format!("{{{AXES},\"findings\":[{{\"severity\":\"must\",\"what\":\" \"}}]}}"))).unwrap_err().contains("needs `what`"));
        assert!(parse(&block(&format!("{{{AXES},\"findings\":[{{\"severity\":\"maybe\",\"what\":\"x\"}}]}}"))).unwrap_err().contains("not a review"));
    }
}
