//! The owner's rules for the subagents of `agent_run` as the daemon holds them (agents.md section 2a), and the watch on a silent
//! child: a running subagent with no model request and no tool call for `agents.silentMinutes` gets its parent ONE note per silence.
//! It informs; it never stops the child. The time is passed in, so the tests never sleep.

use chrono::{DateTime, Utc};

use super::super::{notes, Agent};
use super::WorkerRules;

impl Agent {
    /// `settings.agents`: the worker model and the minutes of silence (the daemon sets them at start and after each change).
    pub fn set_worker_rules(&self, rules: WorkerRules) {
        self.children.set_rules(rules);
    }

    pub fn worker_rules(&self) -> WorkerRules {
        self.children.rules()
    }

    /// Note to each parent the running children that were silent for `agents.silentMinutes` at `now` and were not reported in this
    /// silence. How many notes were queued.
    pub fn check_silent_children(&self, now: DateTime<Utc>) -> usize {
        let minutes = self.children.rules().silent_minutes.clamp(1, 120);
        let silent = self.children.silent(now, chrono::Duration::minutes(minutes.into()));
        for (parent, title, id, quiet) in &silent {
            self.notes.push(parent, notes::NoteKind::Silent, id, notes::silent(title, id, *quiet));
        }
        silent.len()
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;
    use tokio::sync::watch;

    use super::super::registry::{Child, Children, Job};
    use super::super::{ChildStatus, ChildView};

    fn child(parent: &str, id: &str, watched: bool) -> Child {
        Child {
            parent: parent.into(),
            view: ChildView::new(id.into(), format!("job {id}"), "general".into(), ChildStatus::Running),
            job: Job { model_ref: String::new(), max_iterations: 3, block: String::new(), text: None, fixed_return: false, decisions: false, watched, contract: None },
            started: None,
            end: watch::channel(None).0,
            last_emit: None,
            interrupted: false,
            coder: None,
            watch: Default::default(),
            rows: Default::default(),
            remote: None,
        }
    }

    #[test]
    fn a_silent_child_is_reported_once_per_silence_and_never_after_it_ended() {
        let c = Children::default();
        c.insert(child("p", "c1", true));
        c.insert(child("p", "c2", false));
        let t0 = c.started("c1").unwrap().started_at.unwrap();
        c.started("c2");
        let ten = Duration::minutes(10);
        assert!(c.silent(t0 + Duration::minutes(9), ten).is_empty(), "9 minutes is not yet 10");
        assert_eq!(c.silent(t0 + Duration::minutes(11), ten), vec![("p".into(), "job c1".into(), "c1".into(), 11)], "a workflow worker (not watched) is never reported");
        assert!(c.silent(t0 + Duration::minutes(30), ten).is_empty(), "one note per silence, however long it lasts");
        // A model request ends the silence; a new silence gets a new note, counted from the request.
        c.active("c1", t0 + Duration::minutes(31), "cheap::worker");
        assert!(c.silent(t0 + Duration::minutes(40), ten).is_empty());
        assert_eq!(c.silent(t0 + Duration::minutes(42), ten)[0].3, 11);
        assert_eq!(c.ran_on("c1").as_deref(), Some("cheap::worker"));
        // A tool call ends it too (its time is the clock's, now).
        c.note_call("c1", "read_file", &serde_json::json!({"path": "/a"}), "read /a");
        let now = chrono::Utc::now();
        assert!(c.silent(now + Duration::minutes(5), ten).is_empty());
        assert_eq!(c.silent(now + Duration::minutes(11), ten).len(), 1);
        // An ended child is never reported.
        c.active("c1", now, "cheap::worker");
        c.finish("c1", ChildStatus::Done, None, "done".into());
        assert!(c.silent(now + Duration::minutes(60), ten).is_empty());
    }
}
