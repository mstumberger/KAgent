//! After `ProviderStore::migrate` (models.md section 15.1): the references of the settings and of the subagent profiles to a model of a
//! provider that moved are rewritten to the new provider. A reference whose model has no row in the new provider is kept as it is
//! and named in the log; nothing is deleted.

use std::path::Path;

use serde_json::Value;

use kagent_providers::store::Migrated;
use kagent_providers::config::ProvidersFile;

use crate::settings::Settings;

fn is_moved(m: &Migrated, text: &str) -> bool {
    text.split_once("::").is_some_and(|(old, model)| !model.is_empty() && m.moved.contains_key(old))
}

/// Rewrite every string of `value` that is a reference to a moved provider; `at` names where it was, for the log.
fn rewrite(value: &mut Value, at: &str, file: &ProvidersFile, m: &Migrated, log: &mut Vec<String>) {
    match value {
        Value::String(s) if is_moved(m, s) => match m.new_ref(file, s) {
            Some(new) => {
                log.push(format!("{at}: {s} is now {new}"));
                *s = new;
            }
            None => log.push(format!("{at}: {s} is kept, the model is not in {} (nothing was deleted)", m.moved[s.split_once("::").map_or("", |p| p.0)])),
        },
        Value::Array(items) => items.iter_mut().enumerate().for_each(|(i, v)| rewrite(v, &format!("{at}[{i}]"), file, m, log)),
        Value::Object(map) => map.iter_mut().for_each(|(k, v)| rewrite(v, &if at.is_empty() { k.clone() } else { format!("{at}.{k}") }, file, m, log)),
        _ => {}
    }
}

/// The settings (every field that holds a model reference: `chatModel`, `fastModel`, `fallbackModel`, `visionModel`, the compaction and
/// screen watch models, ...) in memory and on disk. Answers the log lines.
pub fn settings(file: &ProvidersFile, m: &Migrated, settings: &mut Settings, path: &Path) -> Vec<String> {
    let mut log = Vec::new();
    let Ok(mut value) = serde_json::to_value(&*settings) else { return log };
    rewrite(&mut value, "", file, m, &mut log);
    if log.iter().any(|l| l.contains(" is now ")) {
        match serde_json::from_value::<Settings>(value) {
            Ok(next) => {
                *settings = next;
                if let Err(e) = settings.save(path) {
                    log.push(format!("settings could not be saved: {e:#}"));
                }
            }
            Err(e) => log.push(format!("settings were not changed: {e}")),
        }
    }
    log
}

/// The `model:` line of each profile file of `<config>/agents`.
pub fn profiles(file: &ProvidersFile, m: &Migrated, dir: &Path) -> Vec<String> {
    let mut log = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return log };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "md") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let mut changed = false;
        let lines: Vec<String> = text
            .lines()
            .map(|line| {
                let Some(value) = line.strip_prefix("model:").map(str::trim).filter(|v| is_moved(m, v)) else { return line.to_string() };
                let at = format!("agents/{}", path.file_name().and_then(|n| n.to_str()).unwrap_or("?"));
                match m.new_ref(file, value) {
                    Some(new) => {
                        log.push(format!("{at}: {value} is now {new}"));
                        changed = true;
                        format!("model: {new}")
                    }
                    None => {
                        log.push(format!("{at}: {value} is kept, the model is not in the new provider (nothing was deleted)"));
                        line.to_string()
                    }
                }
            })
            .collect();
        if changed {
            let mut out = lines.join("\n");
            if text.ends_with('\n') {
                out.push('\n');
            }
            if let Err(e) = std::fs::write(&path, out) {
                log.push(format!("{}: {e}", path.display()));
            }
        }
    }
    log
}

#[cfg(test)]
mod tests;
