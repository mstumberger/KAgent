//! KAgent's models folder in the `models` group, by model file (health.md section 7.2, local-models.md section 13C.6): every `.gguf`
//! that is not a projector, to the library's depth, never through a link. A single file is moved to the trash; a split model is one
//! item that only the Local models page removes (all of its parts); an entry with no model file in it is one item as before. A file
//! whose router preset id a setting names is in use. The llama.cpp prompt cache is listed and never offered.

use std::path::{Component, Path, PathBuf};

use super::guard::clean_text;
use super::model::*;
use super::{models, scan, Cx, Keep};
use crate::health::procfs::Holders;
use crate::health::walk;

/// The library's depth (local-models.md section 9): files in folders up to 3 levels below the models folder.
const DEPTH: usize = 3;
const KIND: &str = "KAgent's own download";
const LEFTOVER: &str = "KAgent's own download, left over (no model uses it)";

fn is_gguf(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
}

fn is_projector(name: &str) -> bool {
    name.to_ascii_lowercase().contains("mmproj")
}

/// `(part, of)` of a shard suffix `-00001-of-00004.gguf`.
fn shard(name: &str) -> Option<(u32, u32)> {
    let stem = name.get(..name.len().checked_sub(5)?).filter(|_| name.to_ascii_lowercase().ends_with(".gguf"))?;
    let (rest, of) = stem.rsplit_once("-of-")?;
    let (_, part) = rest.rsplit_once('-')?;
    let ok = |s: &str| s.len() == 5 && s.chars().all(|c| c.is_ascii_digit());
    (ok(part) && ok(of)).then(|| (part.parse().unwrap_or(0), of.parse().unwrap_or(0)))
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// The model files under `dir`: regular files only (a link is not followed), dot names skipped.
fn model_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() && depth < DEPTH {
            model_files(&p, depth + 1, out);
        } else if t.is_file() && is_gguf(&p) && !is_projector(&name_of(&p)) {
            out.push(p);
        }
    }
}

/// The `.gguf` files that no listed model owns: a projector in a folder with no model file, and a later shard whose first shard is gone.
/// Regular files only, to the library's depth, never through a link.
fn leftovers(dir: &Path, depth: usize, models: &[PathBuf], out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() && depth < DEPTH {
            leftovers(&p, depth + 1, models, out);
        } else if t.is_file() && is_gguf(&p) {
            let name = name_of(&p);
            let orphan = if is_projector(&name) {
                !models.iter().any(|m| m.parent() == p.parent())
            } else if let Some((_, of)) = shard(&name).filter(|(part, _)| *part > 1) {
                let stem = &name[..name.len() - "00001-of-00000.gguf".len()];
                !p.with_file_name(format!("{stem}{:05}-of-{of:05}.gguf", 1)).is_file()
            } else {
                false
            };
            if orphan {
                out.push(p);
            }
        }
    }
}

/// A file whose preset id (`<data>/models/preset-ids.json`) is the model part of a `<provider>::<model>` string of the settings.
pub fn preset_in_use(keep: &Keep, path: &Path) -> Option<String> {
    keep.presets.iter().find(|(id, p)| p == path && keep.model_refs.iter().any(|r| r == id)).map(|(id, _)| format!("in use by KAgent: a model in the settings is {id}"))
}

/// Whether `parent` is the models folder or a folder inside it within the library's depth, with no link on the way.
pub fn inside_models_dir(keep: &Keep, parent: &Path) -> bool {
    let root = &keep.models_dir;
    if root.as_os_str().is_empty() {
        return false;
    }
    let Ok(rel) = parent.strip_prefix(root) else { return false };
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) || rel.components().count() > DEPTH {
        return false;
    }
    matches!((std::fs::canonicalize(parent), std::fs::canonicalize(root)), (Ok(p), Ok(r)) if p == r.join(rel))
}

/// The items of the models folder.
pub fn items(cx: &Cx, holders: &Holders, seen: &[PathBuf]) -> Vec<Item> {
    let root = cx.keep.models_dir.clone();
    if root.as_os_str().is_empty() {
        return Vec::new();
    }
    let mut files = Vec::new();
    model_files(&root, 0, &mut files);
    let mut items = Vec::new();
    for f in &files {
        if cx.budget.stop().is_some() {
            break;
        }
        let (name, rel) = (name_of(f), f.strip_prefix(&root).unwrap_or(f).display().to_string());
        let (part, of) = shard(&name).unwrap_or((1, 1));
        if part > 1 || seen.iter().any(|s| f.starts_with(s)) {
            continue;
        }
        let in_use = models::named_in_strings(&cx.keep, &name).or_else(|| preset_in_use(&cx.keep, f));
        let (id, title) = (format!("models:own:{rel}"), clean_text(&rel, 100));
        if of > 1 {
            let stem = &name[..name.len() - "00001-of-00000.gguf".len()];
            let bytes: u64 = (1..=of).filter_map(|k| std::fs::symlink_metadata(f.with_file_name(format!("{stem}{k:05}-of-{of:05}.gguf"))).ok()).map(|m| std::os::unix::fs::MetadataExt::blocks(&m) * 512).sum();
            // Size on disk, as every other item (`walk::size_of`).
            let item = Item::new(id, KIND, title, bytes).path(f).used(scan::newest_use(f, 0, &cx.budget));
            items.push(match in_use {
                Some(why) => item.blocked(State::InUse, why),
                None => item.blocked(State::ListOnly, format!("a model of {of} parts: remove it on the Local models page (Remove), which removes every part")),
            });
        } else if let Some(parent) = f.parent() {
            items.push(models::trash_item(cx, holders, id, KIND, title, f, parent, in_use));
        }
    }
    // A projector no model uses, and the later shards of a split model whose first shard is gone: leftovers, one item per file
    // (moved to the trash by the owner's click, like any single model file).
    let mut left = Vec::new();
    let owners: Vec<PathBuf> = files.iter().filter(|f| shard(&name_of(f)).is_none_or(|(part, _)| part <= 1)).cloned().collect();
    leftovers(&root, 0, &owners, &mut left);
    for f in &left {
        if cx.budget.stop().is_some() {
            break;
        }
        if seen.iter().any(|s| f.starts_with(s)) {
            continue;
        }
        let (name, rel) = (name_of(f), f.strip_prefix(&root).unwrap_or(f).display().to_string());
        let in_use = models::named_in_strings(&cx.keep, &name);
        if let Some(parent) = f.parent() {
            items.push(models::trash_item(cx, holders, format!("models:own:{rel}"), LEFTOVER, clean_text(&rel, 100), f, parent, in_use));
        }
    }
    // An entry of the folder with no model file in it: one item, as before.
    for p in models::children(&root) {
        if cx.budget.stop().is_some() {
            break;
        }
        if seen.contains(&p) || files.iter().chain(left.iter()).any(|f| f.starts_with(&p)) {
            continue;
        }
        let n = name_of(&p);
        let in_use = models::named_in_strings(&cx.keep, &n);
        items.push(models::trash_item(cx, holders, format!("models:own:{n}"), KIND, clean_text(&n, 100), &p, &root, in_use));
    }
    items
}

/// The llama.cpp prompt cache: its size, never offered (the footprint sweep keeps it under its cap).
pub fn prompt_cache(cx: &Cx) -> Option<Item> {
    let p = cx.keep.prompt_cache.as_ref()?;
    if !std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
        return None;
    }
    let size = walk::size_of(p, Some(cx.budget.within(8)));
    Some(Item::new("models:prompt-cache", "llama.cpp", "llama.cpp prompt cache", size.bytes).path(p).blocked(State::ListOnly, "kept under footprint.promptCacheMaxMb by the sweep; lower that setting to free it"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shard_names_are_read_and_others_are_not() {
        assert_eq!(shard("Big-00001-of-00002.gguf"), Some((1, 2)));
        assert_eq!(shard("Big-00002-of-00002.GGUF"), Some((2, 2)));
        for other in ["small.gguf", "x-1-of-2.gguf", "x-00001-of-00002.bin", ".gguf", ""] {
            assert_eq!(shard(other), None, "{other}");
        }
    }
}
