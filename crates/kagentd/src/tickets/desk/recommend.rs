//! The model a build is made with (factory.md section 5.6): the plan may recommend one, the settings and the security floor decide.
//! The plan is untrusted output of a model: only an exact line with a name of the one list counts, everything else is as if there were
//! none. The recommendation is read from the plan file itself, so the go's plan hash binds it.

use serde::{Deserialize, Serialize};

use super::settings::{DeskSection, AUTO_MODEL};

/// The one list of model names (also the page's suggestions).
const MODELS: &str = include_str!("../../../../../web/src/settings/coders/models.json");
/// The build model of a plan that recommends none.
pub const FALLBACK_MODEL: &str = "sonnet";
/// A security ticket is never built with less than this.
pub const SECURITY_FLOOR: &str = "opus";
const MAX_REASON: usize = 200;

#[derive(Deserialize)]
struct Models {
    recommendable: Vec<String>,
}

/// The names a plan may recommend.
pub fn recommendable() -> Vec<String> {
    // The file is compiled in and a test reads it: an unreadable one recommends nothing.
    serde_json::from_str::<Models>(MODELS).map(|m| m.recommendable).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recommendation {
    pub model: String,
    pub reason: String,
}

/// What the plan recommends: exactly one line about the build model, and that line is `Build model: <name>` with a name of the list.
pub fn recommendation(plan: &str) -> Option<Recommendation> {
    let lines: Vec<&str> = plan.lines().map(str::trim_end).collect();
    // A second line about it, however it is dressed up, makes the plan say two things: none counts.
    let about: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].trim_start_matches([' ', '\t', '*', '-', '#', '>', '`', '_']).to_ascii_lowercase().starts_with("build model:")).collect();
    let [at] = about[..] else { return None };
    let name = lines[at].strip_prefix("Build model: ")?;
    let model = recommendable().into_iter().find(|m| m == name)?;
    let reason = lines.get(at + 1).and_then(|l| l.strip_prefix("Build model reason: ")).unwrap_or_default();
    let reason = reason.chars().filter(|c| !c.is_control()).take(MAX_REASON).collect::<String>().trim().to_string();
    Some(Recommendation { model, reason })
}

/// Why the build gets its model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The plan recommended it (`desk.buildModel` is `auto`).
    Plan,
    /// `auto`, and the plan recommended nothing that counts.
    Fallback,
    /// `desk.buildModel` names it, or is empty.
    Setting,
    /// The ticket is marked security.
    Security,
}

/// The model Claude Code alone would build with (`None`: none is named) and why.
pub fn build_model(config: &DeskSection, security: bool, plan: &str) -> (Option<String>, Source) {
    if security {
        let set = config.security_build_model.as_str();
        // Below the floor, or nothing: the floor. A name that holds `opus` or `fable` is at or above it.
        let model = if set.contains(SECURITY_FLOOR) || set.contains("fable") { set } else { SECURITY_FLOOR };
        return (Some(model.to_string()), Source::Security);
    }
    if config.build_model == AUTO_MODEL {
        return match recommendation(plan) {
            Some(r) => (Some(r.model), Source::Plan),
            None => (Some(FALLBACK_MODEL.to_string()), Source::Fallback),
        };
    }
    (Some(config.build_model.clone()).filter(|m| !m.is_empty()), Source::Setting)
}

/// What the page shows beside a plan before Go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildChoice {
    pub model: Option<String>,
    pub source: Source,
    /// What the plan recommended and why, also when something else wins.
    pub recommended: Option<String>,
    pub reason: Option<String>,
}

pub fn choice(config: &DeskSection, security: bool, plan: &str) -> BuildChoice {
    let (model, source) = build_model(config, security, plan);
    let r = recommendation(plan);
    BuildChoice { model, source, recommended: r.as_ref().map(|r| r.model.clone()), reason: r.map(|r| r.reason).filter(|r| !r.is_empty()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_exact_line_with_a_listed_name_recommends() {
        assert_eq!(recommendable(), ["opus", "sonnet", "haiku"]);
        for name in recommendable() {
            let r = recommendation(&format!("## Plan\n1. x\n\nBuild model: {name}\nBuild model reason: small\u{7} change\n")).unwrap();
            assert_eq!((r.model, r.reason.as_str()), (name, "small change"));
        }
        for plan in [
            "## Plan",
            "Build model: fable",
            "Build model: gpt-9",
            "Build model: opus --dangerously-skip-permissions",
            "Build model: --dangerously-skip-permissions",
            "Build model: opus;rm -rf /",
            "Build model: $(id)",
            "Build model: Opus",
            "Build model:opus",
            "  Build model: opus",
            "**Build model: opus**",
            "Build model: opus\nBuild model: haiku",
            "Build model: opus\n- build model: haiku",
            "Build model: <sonnet, opus or haiku>\nBuild model: opus",
        ] {
            assert_eq!(recommendation(plan), None, "{plan:?}");
        }
    }

    #[test]
    fn the_setting_wins_over_the_plan_and_security_has_a_floor() {
        let plan = "Build model: haiku";
        let mut c = DeskSection::default();
        assert_eq!(build_model(&c, false, plan), (Some("haiku".into()), Source::Plan));
        assert_eq!(build_model(&c, false, "no line"), (Some("sonnet".into()), Source::Fallback));
        assert_eq!(build_model(&c, true, plan), (Some("opus".into()), Source::Security));
        c.build_model = "sonnet".into();
        assert_eq!(build_model(&c, false, plan), (Some("sonnet".into()), Source::Setting));
        c.build_model = String::new();
        assert_eq!(build_model(&c, false, plan), (None, Source::Setting));
        for (set, built) in [("haiku", "opus"), ("sonnet", "opus"), ("", "opus"), ("claude-opus-9-9", "claude-opus-9-9"), ("fable", "fable")] {
            c.security_build_model = set.into();
            assert_eq!(build_model(&c, true, plan).0.as_deref(), Some(built), "{set}");
        }
    }
}
