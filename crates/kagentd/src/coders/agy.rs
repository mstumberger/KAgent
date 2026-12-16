//! Antigravity (`agy`). KAgent runs the official command and nothing else: no private API of the service is used
//! (plans/providers-and-quota.md section 2). `agy --help` of 1.5.18 on this machine prints `--print`, `--output-format
//! (text, json, stream-json)`, `--mode (accept-edits, auto, plan)`, `--model`, `--effort` and `--settings`; it does not print the
//! format of its stream, nor whether the job may come on stdin. This adapter therefore assumes what its flags mirror (the envelope
//! of Claude Code's `stream-json`) and keeps a way out: a run that prints no line of that stream and exits 0 reports its plain
//! output as the answer. The Test of Settings -> Coding agents is where the owner sees whether both hold.

use kagent_core::agent::children::{CoderMode, CoderTool};

use super::adapter::{Adapter, Event, Launch, RunSpec, Verdict};

pub struct Agy;

impl Adapter for Agy {
    fn tool(&self) -> CoderTool {
        CoderTool::Agy
    }

    fn command(&self) -> &'static str {
        "agy"
    }

    fn install_link(&self) -> &'static str {
        "https://antigravity.google"
    }

    fn probe_args(&self) -> &'static [&'static str] {
        &["--help"]
    }

    fn required_options(&self) -> &'static [&'static str] {
        &["--print", "--output-format", "--mode", "--model", "--settings"]
    }

    fn launch(&self, spec: &RunSpec) -> Launch {
        let mut args: Vec<String> = ["--print", "--output-format", "stream-json"].iter().map(|s| s.to_string()).collect();
        let mode = if spec.profile.mode == CoderMode::Plan { "plan" } else { "accept-edits" };
        args.extend(["--mode".into(), mode.into()]);
        // The same settings keys as Claude Code's (`--settings` is "a JSON object of settings.json keys").
        args.extend(["--settings".into(), super::claude::settings_json(spec.deny)]);
        if let Some(model) = spec.model() {
            args.extend(["--model".into(), model.into()]);
        }
        if spec.profile.skip_permissions {
            args.push("--dangerously-skip-permissions".into());
        }
        Launch { args, env: Vec::new() }
    }

    fn parse_line(&self, line: &str) -> Option<Vec<Event>> {
        super::claude::parse_stream(line)
    }

    fn plain_verdict(&self, plain: &str) -> Option<Verdict> {
        let text = plain.trim();
        (!text.is_empty()).then(|| Verdict { ok: true, text: text.to_string(), ..Default::default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::agent::children::CoderProfile;
    use std::path::PathBuf;

    /// From `agy --help` (1.5.18) and the envelope its flags mirror, not recorded from a run.
    const SAMPLE: &str = include_str!("fixtures/agy-print.jsonl");

    fn args(mode: CoderMode, model: Option<&str>) -> Vec<String> {
        let p = CoderProfile { name: format!("agy-{}", mode.id()), description: String::new(), tool: CoderTool::Agy, mode, model: String::new(), skip_permissions: false };
        let deny = [PathBuf::from("/home/o/.config/kagent")];
        Agy.launch(&RunSpec { profile: &p, model, run_id: "r", deny: &deny, mcp_config: None, resume: None }).args
    }

    #[test]
    fn the_command_uses_only_options_the_help_lists_and_never_skips_the_checks() {
        let (plan, edit) = (args(CoderMode::Plan, None), args(CoderMode::Edit, Some("gemini-3")));
        assert_eq!(&plan[..3], ["--print", "--output-format", "stream-json"]);
        assert!(plan.windows(2).any(|w| w == ["--mode", "plan"]) && edit.windows(2).any(|w| w == ["--mode", "accept-edits"]));
        assert!(edit.windows(2).any(|w| w == ["--model", "gemini-3"]));
        for needed in Agy.required_options() {
            assert!(edit.iter().any(|a| a == needed), "{needed} in {edit:?}");
        }
        assert!(![&plan, &edit].iter().any(|a| a.iter().any(|x| x.contains("dangerously") || x == "auto")));
    }

    #[test]
    fn the_stream_is_read_and_plain_output_is_the_way_out() {
        let ev: Vec<Event> = SAMPLE.lines().flat_map(|l| Agy.parse_line(l).unwrap_or_default()).collect();
        assert!(ev.iter().any(|e| matches!(e, Event::Text(t) if t.contains("two files"))));
        let Some(Event::Final(v)) = ev.last() else { panic!("{ev:?}") };
        assert!(v.ok && v.text.starts_with("Renamed"));
        assert_eq!(Agy.parse_line("Renamed the two files."), None, "plain text is not a line of the stream");
        assert_eq!(Agy.plain_verdict("  Renamed.\n").unwrap().text, "Renamed.");
        assert_eq!(Agy.plain_verdict("  \n"), None);
    }
}
