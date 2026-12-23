//! The projector of a model in the router's presets (local-models.md section 13C.1): a model reads images in llama.cpp only with its
//! projector file. Which file belongs to which model is not documented beyond the `--models-dir` layout (a folder with the model and a
//! file named `mmproj*`), so the rule is the folder: a projector in the model's own folder. A download (one Hub repository per folder)
//! shares it among the models of the folder; a folder added from disk gives it only to its one model.

use std::path::{Path, PathBuf};

use super::library::Source;
use super::presets;

/// What a model's folder gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Projector {
    None,
    Use(PathBuf),
    /// No projector, and the page's words why.
    Note(String),
}

fn lower_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn is_gguf(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
}

/// The projector of `model` (its preset id `id`, for the note). Only regular files of the model's own folder count: a link is never
/// followed. Several projectors: the one with `f16` and not `bf16` in its name, else the first by name.
pub fn projector_of(model: &Path, source: Source, id: &str) -> Projector {
    let Some(dir) = model.parent() else { return Projector::None };
    let Ok(rd) = std::fs::read_dir(dir) else { return Projector::None };
    let (mut projectors, mut models) = (Vec::new(), 0usize);
    for e in rd.flatten() {
        let p = e.path();
        if !e.file_type().is_ok_and(|t| t.is_file()) || !is_gguf(&p) {
            continue;
        }
        if lower_name(&p).contains("mmproj") {
            projectors.push(p);
        } else if !presets::is_later_shard(&p) {
            models += 1;
        }
    }
    if projectors.is_empty() {
        return Projector::None;
    }
    if matches!(source, Source::Disk | Source::Foreign) && models > 1 {
        return Projector::Note(format!("{} holds several models and a projector: none was given it", dir.display()));
    }
    projectors.sort();
    let pick = projectors.iter().find(|p| lower_name(p).contains("f16") && !lower_name(p).contains("bf16")).unwrap_or(&projectors[0]).clone();
    // Checked like the model's own path (section 13.2): the model keeps its section, without vision.
    let shown = pick.display().to_string();
    let bad = pick.to_str().is_none().then_some("bytes that are not UTF-8").or_else(|| presets::unsafe_text(&shown));
    match bad {
        Some(what) => Projector::Note(format!("{id}: its projector {} cannot be offered: its path has {what}", shown.escape_debug())),
        None => Projector::Use(pick),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"GGUF").unwrap();
        p
    }

    #[test]
    fn a_downloaded_folder_shares_its_projector_and_the_f16_one_is_picked() {
        let d = tempfile::tempdir().unwrap();
        let q4 = put(d.path(), "repo/gemma-q4.gguf");
        let q8 = put(d.path(), "repo/gemma-q8.gguf");
        assert_eq!(projector_of(&q4, Source::Downloaded, "gemma-q4"), Projector::None, "no projector, no key");
        put(d.path(), "repo/mmproj-BF16.gguf");
        let f16 = put(d.path(), "repo/mmproj-F16.gguf");
        put(d.path(), "repo/mmproj-F32.gguf");
        assert_eq!(projector_of(&q4, Source::Downloaded, "gemma-q4"), Projector::Use(f16.clone()));
        assert_eq!(projector_of(&q8, Source::Downloaded, "gemma-q8"), Projector::Use(f16), "the quantisations of one repository share it");
        let other = put(d.path(), "other/model.gguf");
        assert_eq!(projector_of(&other, Source::Downloaded, "model"), Projector::None, "another folder's projector is not its own");
    }

    #[test]
    fn a_disk_folder_with_several_models_gives_none_and_one_model_gets_the_first_by_name() {
        let d = tempfile::tempdir().unwrap();
        let a = put(d.path(), "mixed/a.gguf");
        put(d.path(), "mixed/b.gguf");
        put(d.path(), "mixed/mmproj-model.gguf");
        let Projector::Note(why) = projector_of(&a, Source::Disk, "a") else { panic!("a note") };
        assert!(why.ends_with("holds several models and a projector: none was given it"), "{why}");
        let one = put(d.path(), "single/x-00001-of-00002.gguf");
        put(d.path(), "single/x-00002-of-00002.gguf");
        let first = put(d.path(), "single/a-mmproj.gguf");
        put(d.path(), "single/b-mmproj.gguf");
        assert_eq!(projector_of(&one, Source::Disk, "x"), Projector::Use(first), "a split set is one model");
    }

    #[test]
    fn a_hostile_projector_path_is_left_out_with_the_reason_and_a_link_is_not_followed() {
        let d = tempfile::tempdir().unwrap();
        let m = put(d.path(), "r/m.gguf");
        put(d.path(), "r/mmproj;x.gguf");
        let Projector::Note(why) = projector_of(&m, Source::Downloaded, "m") else { panic!("a note") };
        assert!(why.starts_with("m: its projector ") && why.ends_with("cannot be offered: its path has a semicolon"), "{why}");
        let n = put(d.path(), "s/n.gguf");
        let outside = put(d.path(), "elsewhere/mmproj-f16.gguf");
        std::os::unix::fs::symlink(&outside, d.path().join("s/mmproj-f16.gguf")).unwrap();
        assert_eq!(projector_of(&n, Source::Downloaded, "n"), Projector::None, "a link is never followed");
    }
}
