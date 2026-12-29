//! KAgent's models folder in the `models` group, by model file (health.md section 7.2, local-models.md section 13C.6): every `.gguf`
//! that is not a projector, to the library's depth, never through a link. A single file is moved to the trash; a split model is one
//! item that only the Local models page removes (all of its parts); an entry with no model file in it is one item as before. A file
//! whose router preset id a setting names is in use. The llama.cpp prompt cache is listed and never offered.

use std::path::{Component, Path, PathBuf};

use crate::models_folder::scan as folder;

use super::guard::clean_text;
use super::model::*;
use super::{models, scan, Cx, Keep};
use crate::health::procfs::Holders;
use crate::health::walk;

/// The library's depth (local-models.md section 9): files in folders up to 3 levels below the models folder.
const DEPTH: usize = 3;
const KIND: &str = "KAgent's own download";
const FOREIGN: &str = "another program's model files";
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

/// The `.gguf` files of the models folder with whether each is KAgent's: under `<root>/kagent/` (its own folders), or recorded in KAgent's own
/// files (`Keep::own_files`, an install made before that folder existed). Regular files only (no link is followed), to the library's depth,
/// with the entry and time caps of the walk (`models-folder.md` section 4); another program's files are shown and never offered.
fn gguf_files(keep: &Keep) -> Vec<(PathBuf, bool)> {
    let own = |p: &Path| keep.own_files.iter().any(|o| o == p);
    folder::walk_root(&keep.models_dir, &is_gguf).files.into_iter().map(|(p, in_kagent)| (p.clone(), in_kagent || own(&p))).collect()
}

/// The `.gguf` files of KAgent's own that no listed model owns: a projector in a folder with no model file, and a later shard whose first
/// shard is gone.
fn leftovers(files: &[(PathBuf, bool)], models: &[PathBuf], out: &mut Vec<PathBuf>) {
    for (p, own) in files {
        if !own {
            continue;
        }
        let name = name_of(p);
        let orphan = if is_projector(&name) {
            !models.iter().any(|m| m.parent() == p.parent())
        } else if let Some((_, of)) = shard(&name).filter(|(part, _)| *part > 1) {
            let stem = &name[..name.len() - "00001-of-00000.gguf".len()];
            !p.with_file_name(format!("{stem}{:05}-of-{of:05}.gguf", 1)).is_file()
        } else {
            false
        };
        if orphan {
            out.push(p.clone());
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
    // KAgent's own folders are one level deeper (`kagent/hf/<author>/<repo>`).
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) || rel.components().count() > DEPTH + usize::from(rel.starts_with(folder::OWN)) {
        return false;
    }
    matches!((std::fs::canonicalize(parent), std::fs::canonicalize(root)), (Ok(p), Ok(r)) if p == r.join(rel))
}

/// Whether KAgent made `path` (a file or folder of the models folder): inside `<models_dir>/kagent/` (never that folder itself), or a file its
/// own records name (`Keep::own_files`). Everything else in the models folder is another program's, and is never moved to the trash.
pub fn kagent_owns(keep: &Keep, path: &Path) -> bool {
    if keep.own_files.iter().any(|o| o == path) {
        return true;
    }
    path.strip_prefix(&keep.models_dir).is_ok_and(|rel| rel.starts_with(folder::OWN) && rel != Path::new(folder::OWN))
}

/// The first folder of `rel` below the models folder: whose it is.
fn first_folder(rel: &str) -> String {
    rel.split('/').next().unwrap_or("").to_string()
}

/// A listing of what another program keeps in the shared models folder: its size, and never an action.
fn foreign_item(cx: &Cx, id: String, title: String, path: &Path, rel: &str) -> Item {
    let size = walk::size_of(path, Some(cx.budget.within(8)));
    Item::new(id, FOREIGN, title, size.bytes).path(path).blocked(State::ListOnly, format!("belongs to another program ({}): KAgent uses it where it is and never removes it", clean_text(&first_folder(rel), 60)))
}

/// The items of the models folder.
pub fn items(cx: &Cx, holders: &Holders, seen: &[PathBuf]) -> Vec<Item> {
    let root = cx.keep.models_dir.clone();
    if root.as_os_str().is_empty() {
        return Vec::new();
    }
    let all = gguf_files(&cx.keep);
    let files: Vec<(PathBuf, bool)> = all.iter().filter(|(p, _)| !is_projector(&name_of(p))).cloned().collect();
    let mut items = Vec::new();
    for (f, own) in &files {
        if cx.budget.stop().is_some() {
            break;
        }
        let (name, rel) = (name_of(f), f.strip_prefix(&root).unwrap_or(f).display().to_string());
        let (part, of) = shard(&name).unwrap_or((1, 1));
        if part > 1 || seen.iter().any(|s| f.starts_with(s)) {
            continue;
        }
        let (id, title) = (format!("models:own:{rel}"), clean_text(&rel, 100));
        if !own {
            items.push(foreign_item(cx, id, title, f, &rel));
            continue;
        }
        let in_use = models::named_in_strings(&cx.keep, &name).or_else(|| preset_in_use(&cx.keep, f));
        if of > 1 {
            let stem = &name[..name.len() - "00001-of-00000.gguf".len()];
            let bytes: u64 = (1..=of).filter_map(|k| std::fs::symlink_metadata(f.with_file_name(format!("{stem}{k:05}-of-{of:05}.gguf"))).ok()).map(|m| std::os::unix::fs::MetadataExt::blocks(&m) * 512).sum();
            // Size on disk, as every other item (`walk::size_of`).
            let item = Item::new(id, KIND, title, bytes).path(f).used(scan::newest_use(f, 0, &cx.budget));
            items.push(match in_use {
                Some(why) => item.blocked(State::InUse, why),
                None => item.blocked(State::ListOnly, format!("a model of {of} parts: remove it on the Download models page (Remove), which removes every part")),
            });
        } else if let Some(parent) = f.parent() {
            items.push(models::trash_item(cx, holders, id, KIND, title, f, parent, in_use));
        }
    }
    // A projector no model uses, and the later shards of a split model whose first shard is gone: leftovers of KAgent's own, one item per
    // file (moved to the trash by the owner's click, like any single model file).
    let mut left = Vec::new();
    let owners: Vec<PathBuf> = files.iter().filter(|(f, _)| shard(&name_of(f)).is_none_or(|(part, _)| part <= 1)).map(|(f, _)| f.clone()).collect();
    leftovers(&all, &owners, &mut left);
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
    // An entry of the folder with no model file in it: another program's, listed with its size and never offered. KAgent's own folder is
    // listed by its files and never offered whole.
    for p in models::children(&root) {
        if cx.budget.stop().is_some() {
            break;
        }
        if seen.contains(&p) || p.file_name().is_some_and(|n| n == folder::OWN) || all.iter().any(|(f, _)| f.starts_with(&p)) {
            continue;
        }
        let n = name_of(&p);
        items.push(foreign_item(cx, format!("models:own:{n}"), clean_text(&n, 100), &p, &n));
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
