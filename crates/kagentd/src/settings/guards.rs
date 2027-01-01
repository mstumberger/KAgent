//! A misspelt guard ends stricter and is said (config.md section 2.1). A guard is a setting that restricts: the permission mode, the tool
//! overrides, the hooks, the network guard, remote access, the allow list. What of one cannot be read counts as its strictest reading,
//! the daemon starts all the same, and every page that connects gets a notice that names the file and the key.

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use serde_json::Value;

use kagent_core::permission::{PermissionMode, ToolOverride};
use kagent_core::protocol::AgentEvent;

use super::{PrivilegeMethodSerde, Settings};
use crate::hooks::config::HooksSection;
use crate::net::guard::settings::NetguardSection;
use crate::sections::{closest, SectionError};

/// Something in a file of the owner's that KAgent cannot read as it stands, in words for the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub file: &'static str,
    /// The key as the file has it.
    pub key: String,
    pub text: String,
}

impl Problem {
    pub fn new(file: &'static str, key: impl Into<String>, text: impl Into<String>) -> Self {
        Self { file, key: key.into(), text: text.into() }
    }

    /// The notice of this problem (notices.md section 9): one toast per key, which stays until it is closed.
    pub fn event(&self) -> AgentEvent {
        AgentEvent::keyed_notice("warn", format!("{}: {}", self.file, self.text), format!("guard:{}:{}", self.file, self.key))
    }
}

const FILE: &str = "settings.json";

/// Every key a settings file may have at its top level.
static KEYS: LazyLock<Vec<String>> = LazyLock::new(|| match crate::settings_tool::keys::full_view(&Settings::defaults()) {
    Value::Object(m) => m.keys().cloned().collect(),
    _ => Vec::new(),
});

/// ` (did you mean "x"?)`, when a known name is one or two letters away.
pub fn hint(name: &str, known: &[String]) -> String {
    closest(name, known).map(|k| format!(" (did you mean \"{k}\"?)")).unwrap_or_default()
}

/// A word of the owner's file as a notice shows it.
fn shown(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(40).collect()
}

/// The word of an override, without case; anything else is `deny`.
fn override_of(word: &str) -> ToolOverride {
    ToolOverride::parse(&word.trim().to_lowercase()).unwrap_or(ToolOverride::Deny)
}

fn rank(o: ToolOverride) -> u8 {
    match o {
        ToolOverride::Allow => 0,
        ToolOverride::Ask => 1,
        ToolOverride::Deny => 2,
    }
}

/// The tool an override of an unknown name was most likely meant for. The tools of an MCP server come and go with it.
fn meant_for<'a>(name: &str, tools: &'a [String]) -> Option<&'a String> {
    if tools.is_empty() || kagent_core::tools::is_mcp(name) || tools.iter().any(|t| t == name) {
        return None;
    }
    closest(name, tools)
}

/// `toolOverrides` as the engine takes them. A value that is not `allow`, `ask` or `deny` (without case) is `deny`. An override under a
/// name no tool of `tools` has also restricts the tool it was meant for; it never allows anything there.
pub fn parse_overrides(raw: &BTreeMap<String, String>, tools: &[String]) -> HashMap<String, ToolOverride> {
    let mut out: HashMap<String, ToolOverride> = raw.iter().map(|(tool, word)| (tool.clone(), override_of(word))).collect();
    for (name, word) in raw {
        let o = override_of(word);
        if let Some(tool) = meant_for(name, tools).filter(|_| o != ToolOverride::Allow) {
            let held = out.entry(tool.clone()).or_insert(o);
            if rank(o) > rank(*held) {
                *held = o;
            }
        }
    }
    out
}

impl Settings {
    /// The keys at the top level nobody reads.
    fn unknown_keys(&self) -> impl Iterator<Item = &String> {
        self.extra.keys().filter(|k| !KEYS.contains(k))
    }

    /// The value of a key that is a misspelling of the guard `key`.
    fn misspelt(&self, key: &str) -> Option<&Value> {
        self.unknown_keys().find(|k| closest(k, &KEYS).is_some_and(|c| c == key)).and_then(|k| self.extra.get(k))
    }

    /// After a load: a misspelt `permissionMode` is read-only, a misspelt `privilege` is none, and what a misspelt `toolOverrides`
    /// restricts is restricted. The owner can still change each on the screen.
    pub(super) fn read_strictly(&mut self) {
        if self.misspelt("permissionMode").is_some() {
            self.permission_mode = PermissionMode::ReadOnly;
        }
        if self.misspelt("privilege").is_some() {
            self.privilege = PrivilegeMethodSerde::None;
        }
        let Some(Value::Object(meant)) = self.misspelt("toolOverrides").cloned() else { return };
        for (tool, word) in meant {
            let o = override_of(word.as_str().unwrap_or(""));
            let held = self.tool_overrides.get(&tool).map(|w| override_of(w));
            if o != ToolOverride::Allow && held.is_none_or(|h| rank(o) > rank(h)) {
                self.tool_overrides.insert(tool, if o == ToolOverride::Ask { "ask" } else { "deny" }.into());
            }
        }
    }

    fn check_hooks(&self) -> Result<(), SectionError> {
        self.section::<HooksSection>("hooks")?.validate()
    }

    fn check_netguard(&self) -> Result<(), SectionError> {
        self.section::<NetguardSection>("netguard")?.validate()
    }

    /// Why the hooks of the file cannot be read, when they cannot: none runs then, and every tool call asks (hooks.md section 3).
    pub fn hooks_unreadable(&self) -> Option<String> {
        match self.check_hooks() {
            Err(e) => Some(e.to_string()),
            Ok(()) => self.misspelt("hooks").map(|_| "\"hooks\" is misspelt".to_string()),
        }
    }

    /// Why the network guard's settings cannot be read, when they cannot: blocking is off then, and detection has its defaults.
    pub fn netguard_unreadable(&self) -> Option<String> {
        match self.check_netguard() {
            Err(e) => Some(e.to_string()),
            Ok(()) => self.misspelt("netguard").map(|_| "\"netguard\" is misspelt".to_string()),
        }
    }

    /// The sections a change must leave readable. A guard section that was damaged in the file before and is not touched by the change
    /// does not stop it (`before`: the settings it started from).
    pub fn validate_change(&self, before: &Settings) -> Result<(), SectionError> {
        self.validate_sections()?;
        for (key, check) in [("hooks", Self::check_hooks as fn(&Self) -> Result<(), SectionError>), ("netguard", Self::check_netguard)] {
            if self.extra.get(key) != before.extra.get(key) {
                check(self)?;
            }
        }
        Ok(())
    }

    /// What of `settings.json` the owner should correct, and what holds until then. `tools`: the names of the tools.
    pub fn problems(&self, tools: &[String]) -> Vec<Problem> {
        let mut out = Vec::new();
        for key in self.unknown_keys() {
            let until = match closest(key, &KEYS).map(String::as_str) {
                Some("permissionMode") => " KAgent started in read-only mode because of it.",
                Some("privilege") => " Until it is corrected nothing runs as root.",
                Some("toolOverrides") => " What it denies or asks for is in force, what it allows is not.",
                Some("hooks") => " Until it is corrected every tool call asks.",
                Some("netguard") => " Until it is corrected blocking at the router is off.",
                _ => " It is not used.",
            };
            out.push(Problem::new(FILE, key, format!("\"{}\" is not a setting KAgent knows{}.{until}", shown(key), hint(key, &KEYS))));
        }
        for (tool, word) in &self.tool_overrides {
            let key = format!("toolOverrides.{}", shown(tool));
            if ToolOverride::parse(&word.trim().to_lowercase()).is_none() {
                out.push(Problem::new(FILE, &key, format!("\"{key}\" is \"{}\", not allow, ask or deny. The tool is denied until it is corrected.", shown(word))));
            }
            if !tools.is_empty() && !kagent_core::tools::is_mcp(tool) && !tools.contains(tool) {
                let until = match meant_for(tool, tools) {
                    Some(near) if override_of(word) != ToolOverride::Allow => format!(" It counts for \"{near}\" until it is corrected."),
                    _ => " It is not used.".into(),
                };
                out.push(Problem::new(FILE, format!("{key}:name"), format!("\"{key}\" names no tool{}.{until}", hint(tool, tools))));
            }
        }
        if let Err(e) = self.check_hooks() {
            out.push(Problem::new(FILE, "hooks", format!("the hooks cannot be read: {e}. None of them runs, and every tool call asks until it is corrected.")));
        }
        if let Err(e) = self.check_netguard() {
            out.push(Problem::new(FILE, "netguard", format!("the network guard's settings cannot be read: {e}. Blocking at the router is off until it is corrected.")));
        }
        if let Some(why) = crate::remote::unreadable(self) {
            out.push(Problem::new(FILE, "remote", format!("remote access cannot be read: {why}. It is off until it is corrected.")));
        }
        out
    }
}
