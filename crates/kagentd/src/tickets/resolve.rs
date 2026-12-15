//! A project by NAME for the tool (factory.md section 3.4): the registry's name, ignoring case, then the folder's name.

use super::Tickets;

/// What a name came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Resolved {
    /// The canonical folder and the registry's name.
    Found(String, String),
    /// No project of that name.
    Unknown,
    /// More than one folder has that name: (name, folder) of each.
    Ambiguous(Vec<(String, String)>),
}

/// The names of the registry, for a question.
pub fn names(hub: &Tickets) -> Vec<String> {
    hub.projects().and_then(|r| r.list().ok()).map(|l| l.into_iter().map(|e| e.name).collect()).unwrap_or_default()
}

pub fn resolve(hub: &Tickets, name: &str) -> Resolved {
    let name = name.trim();
    let entries = hub.projects().and_then(|r| r.list().ok()).unwrap_or_default();
    let by_name: Vec<_> = entries.iter().filter(|e| e.name.eq_ignore_ascii_case(name)).collect();
    if let [one] = by_name.as_slice() {
        return Resolved::Found(one.path.clone(), one.name.clone());
    }
    let by_folder: Vec<_> = entries.iter().filter(|e| crate::projects::folder_name(&e.path).eq_ignore_ascii_case(name)).collect();
    match by_folder.as_slice() {
        [] => Resolved::Unknown,
        [one] => Resolved::Found(one.path.clone(), one.name.clone()),
        many => Resolved::Ambiguous(many.iter().map(|e| (e.name.clone(), e.path.clone())).collect()),
    }
}

/// The question that asks for the project again, as the owner would hear it.
pub fn question(hub: &Tickets, asked: Option<&str>, resolved: Option<&Resolved>) -> String {
    let list = names(hub);
    let options = if list.is_empty() { String::new() } else { format!(": {}", list.join(", ")) };
    match (asked, resolved) {
        (Some(a), Some(Resolved::Ambiguous(c))) => {
            let c: Vec<String> = c.iter().map(|(n, p)| format!("{n} ({p})")).collect();
            format!("{a:?} matches {}: which one is it for?", c.join(" and "))
        }
        (Some(a), Some(Resolved::Unknown)) => format!("there is no project called {a:?}: which project is it for{options}?"),
        _ => format!("which project is it for{options}?"),
    }
}
