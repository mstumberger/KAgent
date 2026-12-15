//! Where typing goes, in words the owner can check (voice.md section 12, "the window is named"): the confirmation of a call that
//! types says the REAL tab or window, found by `Tool::prime` just before the question, not only the words the model gave.

use std::sync::Mutex;

use serde_json::Value;

use super::terminal::Term;
use crate::platform::active::Focused;

/// The name found for the last call primed: kept with the input it was found for, so another call never reads it.
#[derive(Default)]
pub struct Named(Mutex<Option<(String, String)>>);

impl Named {
    pub fn set(&self, input: &Value, name: String) {
        *self.0.lock().unwrap() = Some((input.to_string(), name));
    }
    pub fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
    /// The name found for exactly this input.
    pub fn get(&self, input: &Value) -> Option<String> {
        let want = input.to_string();
        self.0.lock().unwrap().as_ref().filter(|(key, _)| key == &want).map(|(_, name)| name.clone())
    }
}

/// A terminal tab: its program, folder and title.
pub fn term(t: &Term) -> String {
    let title = if t.title.trim().is_empty() { String::new() } else { format!(", titled '{}'", crate::util::truncate_str(t.title.trim(), 60)) };
    format!("the {} tab running {} in {}{}", t.app, t.program, t.cwd, title)
}

/// The focused window: its title and program.
pub fn focused(f: &Focused) -> String {
    let class = if f.class.trim().is_empty() { String::new() } else { format!(" ({})", f.class.trim()) };
    format!("the focused window '{}'{}", crate::util::truncate_str(f.title.trim(), 80), class)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_name_belongs_to_the_input_it_was_found_for() {
        let n = Named::default();
        n.set(&json!({"action": "send", "target": "claude"}), "the konsole tab".into());
        assert_eq!(n.get(&json!({"action": "send", "target": "claude"})).as_deref(), Some("the konsole tab"));
        assert_eq!(n.get(&json!({"action": "send", "target": "other"})), None);
        n.clear();
        assert_eq!(n.get(&json!({"action": "send", "target": "claude"})), None);
    }

    #[test]
    fn a_tab_and_a_window_are_described_with_what_the_owner_sees() {
        let t = Term { id: "konsole:x".into(), app: "konsole".into(), title: "build".into(), program: "claude".into(), cwd: "/work/app".into() };
        assert_eq!(term(&t), "the konsole tab running claude in /work/app, titled 'build'");
        assert_eq!(focused(&Focused { class: "org.kde.konsole".into(), title: "notes".into(), pid: 1 }), "the focused window 'notes' (org.kde.konsole)");
    }

    /// The question of a call that types names the window it will type into, as found: a tab, the focused window, and the
    /// words of the model when the lookup found nothing. A name found for another input is not used.
    #[test]
    fn the_question_names_the_tab_or_window_it_types_into() {
        use crate::tool::Tool;
        let tool = super::super::terminal::Terminal::new();
        let send = json!({"action": "send", "target": "claude app", "text": "go on"});
        assert!(!tool.assess(&send).summary.contains("tab running"), "nothing found yet: only the words");
        let t = Term { id: "konsole:x".into(), app: "konsole".into(), title: "build".into(), program: "claude".into(), cwd: "/work/app".into() };
        tool.named.set(&send, term(&t));
        assert_eq!(tool.assess(&send).summary, "type into terminal 'claude app' (the konsole tab running claude in /work/app, titled 'build'): go on");
        assert!(!tool.assess(&json!({"action": "send", "target": "claude app", "text": "other"})).summary.contains("tab running"));

        let input = super::super::focus::Input::new();
        let typed = json!({"action": "type", "text": "hello"});
        assert_eq!(input.assess(&typed).summary, "type \"hello\" into the focused window");
        input.named.set(&typed, focused(&Focused { class: "org.kde.konsole".into(), title: "notes".into(), pid: 1 }));
        assert_eq!(input.assess(&typed).summary, "type \"hello\" into the focused window 'notes' (org.kde.konsole)");
        // A call that names its window says that window.
        assert_eq!(input.assess(&json!({"action": "type", "text": "hello", "window": "Notes"})).summary, "type \"hello\" into 'Notes'");
    }
}
