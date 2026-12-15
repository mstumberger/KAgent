//! The workflows that come with KAgent (workflows.md section 2): the files of `workflows/` in the source tree, built in,
//! read-only. A file of the config folder cannot use their names.

use super::definition::{Definition, Kind};

const FILES: [(&str, &str); 7] = [
    ("plan-implement-review", include_str!("../../../../workflows/plan-implement-review.yaml")),
    ("implement-review", include_str!("../../../../workflows/implement-review.yaml")),
    ("implement-review-coder", include_str!("../../../../workflows/implement-review-coder.yaml")),
    ("implement-review-ticket", include_str!("../../../../workflows/implement-review-ticket.yaml")),
    ("team-ticket", include_str!("../../../../workflows/team-ticket.yaml")),
    ("plan-only", include_str!("../../../../workflows/plan-only.yaml")),
    ("review-only", include_str!("../../../../workflows/review-only.yaml")),
];

pub fn names() -> Vec<&'static str> {
    FILES.iter().map(|(n, _)| *n).collect()
}

pub fn is_shipped(name: &str) -> bool {
    FILES.iter().any(|(n, _)| *n == name)
}

/// The shipped definitions. They are checked by the tests, so a failure here is a bug of the build.
pub fn all(known_profile: &dyn Fn(Kind, &str) -> bool) -> Vec<Definition> {
    FILES.iter().filter_map(|(name, text)| Definition::parse(text, name, known_profile).map_err(|e| tracing::error!("shipped workflow {name}: {e}")).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_workflow_is_valid() {
        let known = |kind: Kind, p: &str| match kind { Kind::Subagent => super::super::roles::profile(p).is_some(), Kind::Coder => p.starts_with("claude-") || p.starts_with("codex-") };
        for (name, text) in FILES {
            let d = Definition::parse(text, name, &known).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(d.name, name);
        }
        assert_eq!(all(&known).len(), 7);
    }
}
