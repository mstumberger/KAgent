//! Models (docs/specs/health.md section 7.2, group `models`): Ollama's, the Hugging Face hub cache, KAgent's own downloads and OCR engines,
//! and other programs' model folders. The model KAgent's settings name is `inUse` and cannot be ticked.

use std::path::{Path, PathBuf};

use super::guard::{clean_text, valid_ref};
use super::model::*;
use super::scan;
use super::{Cx, Keep};
use crate::health::collect::Ran;
use crate::health::parse::parse_size;
use crate::health::procfs::Holders;
use crate::health::walk;

#[derive(Debug, Clone, PartialEq)]
pub struct OllamaModel {
    pub name: String,
    pub bytes: u64,
    pub modified: String,
}

/// `ollama list`: a table whose columns are separated by two or more spaces (`NAME  ID  SIZE  MODIFIED`).
pub fn parse_ollama_list(out: &str) -> Result<Vec<OllamaModel>, String> {
    let mut lines = out.lines().filter(|l| !l.trim().is_empty());
    let head = lines.next().ok_or("empty output")?;
    if !head.trim_start().starts_with("NAME") {
        return Err("not the table of ollama list".into());
    }
    let cut = |l: &str| -> Vec<String> { l.split("  ").map(str::trim).filter(|c| !c.is_empty()).map(String::from).collect() };
    Ok(lines
        .filter_map(|l| {
            let c = cut(l);
            (c.len() >= 3).then(|| OllamaModel { name: c[0].clone(), bytes: parse_size(&c[2]).unwrap_or(0), modified: c.get(3).cloned().unwrap_or_default() })
        })
        .collect())
}

/// `models--org--name` as `org/name (model)`.
pub fn hub_title(dir: &str) -> Option<String> {
    let (kind, rest) = dir.split_once("--")?;
    let kind = match kind {
        "models" => "model",
        "datasets" => "dataset",
        "spaces" => "space",
        _ => return None,
    };
    Some(format!("{} ({kind})", rest.replace("--", "/")))
}

/// The setting that names this model, if any: `name` is an Ollama name, `repo` an `org/name`, `file` a file or folder name.
pub fn named_by_settings(keep: &Keep, name: &str) -> Option<String> {
    let n = name.to_ascii_lowercase();
    let base = n.strip_suffix(":latest").unwrap_or(&n).to_string();
    let hit = keep.model_refs.iter().any(|r| {
        let r = r.to_ascii_lowercase();
        let rb = r.strip_suffix(":latest").unwrap_or(&r);
        rb == base || (base.len() >= 5 && rb.contains(&base))
    });
    hit.then(|| format!("in use by KAgent: a model in the settings is {name}"))
}

pub fn named_in_strings(keep: &Keep, name: &str) -> Option<String> {
    let n = name.to_ascii_lowercase();
    let stem = n.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or_else(|| n.clone());
    (n.len() >= 4 && keep.settings_strings.iter().any(|s| s.contains(&n) || (stem.len() >= 4 && s.contains(&stem)))).then(|| format!("in use by KAgent: {name} appears in the settings"))
}

fn trash_item(cx: &Cx, holders: &Holders, id: String, kind: &str, title: String, path: &Path, parent: &Path, in_use: Option<String>) -> Item {
    let meta = std::fs::symlink_metadata(path);
    let size = walk::size_of(path, Some(cx.budget.within(8)));
    let mut item = Item::new(id, kind, title, size.bytes).path(path).used(scan::newest_use(path, 2, &cx.budget));
    if meta.as_ref().is_ok_and(|m| m.file_type().is_symlink()) {
        item.detail = format!("a link to {}: only the link is moved, the target stays", clean_text(&std::fs::read_link(path).map(|t| t.display().to_string()).unwrap_or_default(), 120));
    }
    let held = holders.holding(path);
    if let Some(why) = in_use {
        return item.blocked(State::InUse, why);
    }
    if !held.is_empty() {
        return item.blocked(State::InUse, format!("a running process holds it (pid {})", held.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ")));
    }
    item.warn("Downloaded again at the model's size, if you want it back.").plan(State::Warn, Plan::Trash { path: path.to_path_buf(), parent: parent.to_path_buf() })
}

/// The folders whose children may be moved to the trash, with what each is: the remover accepts a parent only from this list.
pub fn trash_parents(cx: &Cx) -> Vec<PathBuf> {
    let mut v = vec![cx.dirs.hf_hub.clone()];
    if !cx.keep.models_dir.as_os_str().is_empty() {
        v.push(cx.keep.models_dir.clone());
    }
    v.extend(cx.keep.ocr_root.clone());
    v.extend(cx.dirs.other_model_folders().into_iter().map(|(_, p)| p));
    v
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))).collect()).unwrap_or_default();
    v.sort();
    v
}

fn folder_items(cx: &Cx) -> Vec<Item> {
    let holders = cx.holders();
    let mut items: Vec<Item> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // The Hugging Face hub cache.
    for p in children(&cx.dirs.hf_hub) {
        if cx.budget.stop().is_some() {
            break;
        }
        let Some(title) = hub_title(&name_of(&p)) else { continue };
        let repo = title.split(" (").next().unwrap_or("").to_string();
        let in_use = named_by_settings(&cx.keep, &repo);
        items.push(trash_item(cx, &holders, format!("models:hf:{}", name_of(&p)), "Hugging Face", title, &p, &cx.dirs.hf_hub, in_use));
        seen.push(p);
    }
    // KAgent's own downloaded models.
    if !cx.keep.models_dir.as_os_str().is_empty() {
        for p in children(&cx.keep.models_dir) {
            if cx.budget.stop().is_some() || seen.contains(&p) {
                continue;
            }
            let n = name_of(&p);
            let in_use = named_in_strings(&cx.keep, &n);
            items.push(trash_item(cx, &holders, format!("models:own:{n}"), "KAgent's own download", clean_text(&n, 100), &p, &cx.keep.models_dir, in_use));
            seen.push(p);
        }
    }
    // KAgent's OCR engines.
    if let Some(root) = &cx.keep.ocr_root {
        for (dir, title) in [("lit", "OCR engine (program)"), ("models", "OCR model package"), ("tessdata", "OCR language data")] {
            let p = root.join(dir);
            if std::fs::symlink_metadata(&p).is_ok() {
                let in_use = cx.keep.ocr_in_use.then(|| "in use by KAgent: vision.images reads images with the OCR engine".to_string());
                items.push(trash_item(cx, &holders, format!("models:ocr:{dir}"), "KAgent's OCR", title.to_string(), &p, root, in_use));
            }
        }
    }
    // Other programs' model folders.
    for (program, folder) in cx.dirs.other_model_folders() {
        for p in children(&folder) {
            if cx.budget.stop().is_some() {
                break;
            }
            let n = name_of(&p);
            let in_use = named_in_strings(&cx.keep, &n);
            items.push(trash_item(cx, &holders, format!("models:{}:{}", program.to_ascii_lowercase().replace(' ', "-"), p.display()), program, format!("{program}: {}", clean_text(&n, 100)), &p, &folder, in_use));
        }
    }
    items
}

pub async fn list(cx: &Cx) -> GroupList {
    let c = cx.clone();
    let mut items = tokio::task::spawn_blocking(move || folder_items(&c)).await.unwrap_or_default();
    let mut notes = Vec::new();
    if cx.budget.stop().is_none() {
        match list_ollama(cx).await {
            Ok(mut o) => items.append(&mut o),
            Err(why) => notes.push(why),
        }
    }
    let stopped = cx.budget.stop();
    let mut list = GroupList::finish(Group::Models, items, cx.env.now);
    if list.items.is_empty() && !notes.is_empty() {
        return GroupList::unavailable(Group::Models, format!("{}; no other model folder was found", notes.join("; ")));
    }
    if !notes.is_empty() {
        list.note = Some(match list.note.take() {
            Some(n) => format!("{n}; {}", notes.join("; ")),
            None => notes.join("; "),
        });
    }
    if let Some(why) = stopped {
        list = list.cut(why);
    }
    list
}

/// Whether KAgent uses this model right now (checked again when it is removed). `parent` is the folder the entry sits in; empty for an
/// Ollama model.
pub fn in_use_now(cx: &Cx, parent: &Path, name: &str) -> Option<String> {
    if parent.as_os_str().is_empty() {
        named_by_settings(&cx.keep, name)
    } else if parent == cx.dirs.hf_hub {
        let title = hub_title(name)?;
        named_by_settings(&cx.keep, title.split(" (").next().unwrap_or(""))
    } else if Some(parent) == cx.keep.ocr_root.as_deref() {
        cx.keep.ocr_in_use.then(|| "in use by KAgent: vision.images reads images with the OCR engine".to_string())
    } else {
        named_in_strings(&cx.keep, name)
    }
}

/// Ollama's models: asked through its own command, which needs the server.
pub async fn list_ollama(cx: &Cx) -> Result<Vec<Item>, String> {
    match cx.runner.run(&["ollama", "list"]).await {
        Ran::Missing(_) => Err("not available: ollama is not installed".into()),
        Ran::Failed { text, .. } => Err(format!("not available: ollama could not list its models ({})", clean_text(text.lines().next().unwrap_or("failed"), 120))),
        Ran::Out(o) => {
            let models = parse_ollama_list(&o).map_err(|e| format!("not available: ollama list could not be read ({e})"))?;
            Ok(models
                .into_iter()
                .map(|m| {
                    let item = Item::new(format!("models:ollama:{}", m.name), "Ollama", clean_text(&m.name, 100), m.bytes).detail(format!("Ollama, modified {}", clean_text(&m.modified, 40)));
                    if let Some(why) = named_by_settings(&cx.keep, &m.name) {
                        return item.blocked(State::InUse, why);
                    }
                    if !valid_ref(&m.name) {
                        return item.blocked(State::ListOnly, "its name is not safe to pass to a program");
                    }
                    item.warn("Downloaded again at the model's size, if you want it back.").plan(State::Warn, Plan::Cmd(["ollama", "rm", &m.name].map(String::from).to_vec()))
                })
                .collect())
        }
    }
}
