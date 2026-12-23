//! Models, virtual machines and old large files (docs/specs/health.md section 7.2, 7.3, 7.6), on temporary homes and fake programs.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use super::models::{hub_title, parse_ollama_list};
use super::remove::{remove_items, Confirm};
use super::samples::*;
use super::tests::*;
use super::*;
use crate::health::tests_fix::{world, World};
use crate::tools::undo::run_undo_in;

fn confirm(l: &GroupList, ids: &[&str]) -> Confirm {
    Confirm { count: ids.len(), bytes: ids.iter().map(|id| find(l, id).bytes).sum() }
}

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn fake_ollama(w: &World, body: &str) -> std::sync::Arc<dyn crate::health::collect::Runner> {
    let bin = w.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let p = bin.join("ollama");
    crate::testkit::write_program(&p, format!("#!/bin/sh\nprintf '%s\\n' \"ollama $*\" >> '{}'\n{body}\n", w.root.join("calls.log").display()));
    std::sync::Arc::new(crate::health::collect::ExecRunner::new(&w.ctx).search_path(vec![bin]))
}

#[test]
fn ollama_list_and_hub_folder_names_parse() {
    let m = parse_ollama_list(OLLAMA_LIST).unwrap();
    assert_eq!(m.iter().map(|m| (m.name.as_str(), m.bytes, m.modified.as_str())).collect::<Vec<_>>(), vec![("qwen2.5:7b-instruct", 4_700_000_000, "2 weeks ago"), ("llama3.2:latest", 2_000_000_000, "3 months ago"), ("hf.co/org/Name-GGUF:Q4_K_M", 5_100_000_000, "6 days ago")]);
    assert!(parse_ollama_list("Error: could not connect").is_err());
    assert_eq!(parse_ollama_list("NAME ID SIZE MODIFIED\n").unwrap().len(), 0);
    assert_eq!(hub_title("models--org--name").as_deref(), Some("org/name (model)"));
    assert_eq!(hub_title("datasets--a--b").as_deref(), Some("a/b (dataset)"));
    assert!(hub_title(".locks").is_none() && hub_title("random").is_none());
}

fn models_world() -> (World, Cx) {
    let w = world();
    let h = &w.env.home;
    put(&h.join(".cache/huggingface/hub/models--org--small/blobs/b1"), 40_000);
    put(&h.join(".cache/huggingface/hub/models--org--used/blobs/b2"), 40_000);
    put(&h.join(".cache/huggingface/hub/datasets--a--b/blobs/b3"), 8_000);
    put(&h.join(".cache/huggingface/hub/.locks/x"), 10);
    put(&h.join("models/kagent/hf/old.gguf"), 30_000);
    put(&h.join("models/kagent/hf/used.gguf"), 30_000);
    put(&w.root.join("kagent-data/ocr/lit/lit"), 20_000);
    put(&w.root.join("kagent-data/ocr/models/m"), 20_000);
    put(&h.join(".lmstudio/models/pub/model/f.gguf"), 9_000);
    let mut c = cx(&w, Fake::new(&["ollama"], &[("ollama list", OLLAMA_LIST)]));
    c.keep.model_refs = vec!["qwen2.5:7b-instruct".into(), "org/used".into()];
    c.keep.settings_strings = vec!["models/kagent/hf/used.gguf".into()];
    c.keep.ocr_root = Some(w.root.join("kagent-data/ocr"));
    c.keep.ocr_in_use = true;
    (w, c)
}

#[tokio::test]
async fn models_are_listed_with_what_kagent_uses_marked_and_never_tickable() {
    let (_w, c) = models_world();
    let l = list_group(Group::Models, &c).await;
    assert!(l.unavailable.is_none() && l.note.is_none(), "{:?}", l.note);
    let used = find(&l, "models:hf:models--org--used");
    assert!(!used.removable && used.state == State::InUse && used.warning.as_deref().unwrap().starts_with("in use by KAgent"));
    let small = find(&l, "models:hf:models--org--small");
    assert!(small.removable && small.state == State::Warn && small.title == "org/small (model)" && small.how == "moved to the trash" && small.bytes >= 40_000 && small.last_used.is_some());
    assert!(l.items.iter().all(|i| !i.title.contains(".locks")), "a dot folder of the hub is not a model");
    assert_eq!(find(&l, "models:ollama:qwen2.5:7b-instruct").state, State::InUse, "the model the settings name");
    let llama = find(&l, "models:ollama:llama3.2:latest");
    assert!(llama.removable && llama.how == "ollama rm llama3.2:latest" && llama.detail.contains("3 months ago"));
    assert!(find(&l, "models:ollama:hf.co/org/Name-GGUF:Q4_K_M").removable);
    assert_eq!(find(&l, "models:own:kagent/hf/used.gguf").state, State::InUse, "a file whose name is in the settings");
    assert!(find(&l, "models:own:kagent/hf/old.gguf").removable);
    assert!(find(&l, "models:ocr:lit").state == State::InUse && find(&l, "models:ocr:models").state == State::InUse);
    assert!(l.items.iter().any(|i| i.kind == "LM Studio" && i.removable));
    // the model of the settings is also named with `:latest` left out
    let mut c2 = c.clone();
    c2.keep.model_refs = vec!["llama3.2".into()];
    c2.keep.ocr_in_use = false;
    let l2 = list_group(Group::Models, &c2).await;
    assert_eq!(find(&l2, "models:ollama:llama3.2:latest").state, State::InUse);
    assert!(find(&l2, "models:ocr:lit").removable);
}

#[tokio::test]
async fn a_missing_ollama_is_said_and_the_other_folders_are_still_listed() {
    let (w, mut c) = models_world();
    c.runner = Fake::new(&[], &[]);
    let l = list_group(Group::Models, &c).await;
    assert!(l.note.as_deref().unwrap().contains("not available: ollama is not installed"), "{:?}", l.note);
    assert!(l.items.iter().any(|i| i.id == "models:own:kagent/hf/old.gguf"));
    // nothing at all: the reason, never an empty list
    let empty = cx(&w, Fake::new(&[], &[]));
    std::fs::remove_dir_all(w.env.home.join(".cache")).unwrap();
    std::fs::remove_dir_all(w.env.home.join("models")).unwrap();
    std::fs::remove_dir_all(w.env.home.join(".lmstudio")).unwrap();
    let none = list_group(Group::Models, &empty).await;
    assert!(none.items.is_empty() && none.unavailable.as_deref().unwrap().contains("ollama is not installed"), "{:?}", none.unavailable);
    // ollama there but its server is not
    let down = cx(&w, Fake::failing(&["ollama"], "ollama list", "Error: could not connect to ollama app, is it running?"));
    assert!(list_group(Group::Models, &down).await.unavailable.unwrap().contains("could not connect"));
}

#[tokio::test]
async fn models_are_removed_by_the_tools_command_or_the_trash_and_a_model_used_since_is_kept() {
    let (w, mut c) = models_world();
    let l = list_group(Group::Models, &c).await;
    c.runner = fake_ollama(&w, "");
    let want = ["models:ollama:llama3.2:latest", "models:hf:models--org--small", "models:own:kagent/hf/old.gguf"];
    let out = remove_items(&c, &w.ctx, Group::Models, &l, &ids(&want), confirm(&l, &want)).await.unwrap();
    assert!(out.iter().all(|r| r.ok), "{out:?}");
    assert_eq!(std::fs::read_to_string(w.root.join("calls.log")).unwrap().trim(), "ollama rm llama3.2:latest");
    assert!(!w.env.home.join("models/kagent/hf/old.gguf").exists() && w.env.trash.join("files/old.gguf").exists());
    assert!(w.env.trash.join("files/models--org--small/blobs/b1").exists());
    for what in ["models--org--small", "old.gguf"] {
        let ch = w.journal.list(10).into_iter().find(|c| c.summary.contains(what)).unwrap();
        assert!(run_undo_in(&w.ctx, &ch.id, &w.env.home, &w.env.crash_dir).await.unwrap().content.contains("moved back"));
    }
    assert!(w.env.home.join(".cache/huggingface/hub/models--org--small/blobs/b1").exists() && w.env.home.join("models/kagent/hf/old.gguf").exists());
    // the settings now name a model that was listed as free: refused at removal
    let mut c2 = c.clone();
    c2.keep.model_refs.push("org/small".into());
    c2.keep.settings_strings.push("old.gguf".into());
    for id in ["models:hf:models--org--small", "models:own:kagent/hf/old.gguf"] {
        let out = remove_items(&c2, &w.ctx, Group::Models, &l, &ids(&[id]), confirm(&l, &[id])).await.unwrap();
        assert!(!out[0].ok && out[0].error.as_deref().unwrap().contains("in use by KAgent"), "{out:?}");
    }
    assert!(w.env.home.join(".cache/huggingface/hub/models--org--small").exists());
    // what was listed as in use cannot be ticked
    let used = "models:ollama:qwen2.5:7b-instruct";
    let out = remove_items(&c, &w.ctx, Group::Models, &l, &ids(&[used]), confirm(&l, &[used])).await.unwrap();
    assert!(!out[0].ok);
    assert!(!std::fs::read_to_string(w.root.join("calls.log")).unwrap().contains("qwen"));
}

#[tokio::test]
async fn a_model_name_that_could_be_an_option_is_listed_and_never_passed() {
    let w = world();
    let bad = "NAME ID SIZE MODIFIED\n-rf  abc  1.0 GB  now\nok:1  abc  1.0 GB  now\n";
    let c = cx(&w, Fake::new(&["ollama"], &[("ollama list", bad)]));
    let l = list_group(Group::Models, &c).await;
    let o = find(&l, "models:ollama:-rf");
    assert!(!o.removable && o.state == State::ListOnly);
    assert!(find(&l, "models:ollama:ok:1").removable);
}

#[tokio::test]
async fn virtual_machine_images_are_listed_and_never_removable() {
    let w = world();
    let h = &w.env.home;
    put(&h.join(".local/share/libvirt/images/a.qcow2"), 4_000_000);
    put(&h.join("VirtualBox VMs/vm/vm.vdi"), 3_000_000);
    put(&h.join("Downloads/big.iso"), 2_000_000);
    put(&h.join("Downloads/small.iso"), 100_000);
    put(&h.join(".hidden/x.qcow2"), 3_000_000);
    put(&h.join("Downloads/notes.txt"), 3_000_000);
    old(&h.join("Downloads/big.iso"), 10);
    let mut c = cx(&w, Fake::new(&[], &[]));
    c.params = Params { days: None, min_mb: Some(1) };
    let l = list_group(Group::Vms, &c).await;
    let names: Vec<&str> = l.items.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(names, vec!["a.qcow2", "vm.vdi", "big.iso"], "{names:?}");
    assert!(l.items.iter().all(|i| !i.removable && i.state == State::ListOnly && i.warning.as_deref().unwrap().contains("virt-manager") && i.how.is_empty() && i.last_used.is_some()));
    assert_eq!(l.items[0].detail, "libvirt (user session)");
    assert_eq!(l.items[1].detail, "VirtualBox");
    assert!(l.note.as_deref().unwrap().contains("GNOME Boxes"));
    // the route refuses the group, and the old-files group never takes an image
    let id = l.items[0].id.clone();
    assert_eq!(remove_items(&c, &w.ctx, Group::Vms, &l, &ids(&[&id]), confirm(&l, &[&id])).await.err(), Some(super::remove::RemoveError::ListOnly));
    let img = h.join("Downloads/big.iso");
    let mut item = Item::new("old:x", "file", "big.iso", 5).plan(State::Warn, Plan::Trash { path: img.clone(), parent: img.parent().unwrap().to_path_buf() });
    item.stamp = None;
    let l2 = GroupList { items: vec![item.clone()], ..Default::default() };
    let out = remove_items(&c, &w.ctx, Group::Old, &l2, &ids(&["old:x"]), Confirm { count: 1, bytes: 5 }).await.unwrap();
    assert!(!out[0].ok && out[0].error.as_deref().unwrap().contains("virtual machine image"), "{out:?}");
    assert!(img.exists());
}

fn old_world() -> (World, Cx) {
    let w = world();
    let h = &w.env.home;
    put(&h.join("Videos/big.mkv"), 2_000_000);
    put(&h.join("Videos/new.mkv"), 2_000_000);
    put(&h.join("Videos/small.mkv"), 100);
    put(&h.join(".config/app/huge"), 2_000_000);
    put(&h.join("proj/.git/HEAD"), 10);
    put(&h.join("proj/data.bin"), 2_000_000);
    put(&h.join("kagentdata/models/m.bin"), 2_000_000);
    put(&h.join("Docs/disk.qcow2"), 2_000_000);
    put(&h.join("Videos/read.mkv"), 2_000_000);
    put(&w.root.join("outside/target.bin"), 2_000_000);
    std::os::unix::fs::symlink(w.root.join("outside/target.bin"), h.join("Videos/link.mkv")).unwrap();
    for p in ["Videos/big.mkv", "Videos/small.mkv", ".config/app/huge", "proj/data.bin", "kagentdata/models/m.bin", "Docs/disk.qcow2", "Videos/read.mkv", "outside/target.bin"] {
        let base = if p.starts_with("outside") { w.root.clone() } else { h.clone() };
        old(&base.join(p), 400);
    }
    // read last week, changed long ago
    let t = std::fs::FileTimes::new().set_accessed(std::time::SystemTime::now());
    std::fs::File::open(h.join("Videos/read.mkv")).unwrap().set_times(t).unwrap();
    let mut c = cx(&w, Fake::new(&[], &[]));
    c.params = Params { days: None, min_mb: Some(1) };
    c.keep.own_dirs = vec![h.join("kagentdata")];
    (w, c)
}

#[tokio::test]
async fn old_files_leave_out_everything_that_is_never_touched() {
    let (w, c) = old_world();
    let l = list_group(Group::Old, &c).await;
    let titles: Vec<&str> = l.items.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(titles, vec!["big.mkv"], "not: a new file, a small one, a dot folder, a version-controlled tree, KAgent's data, a link, a VM image, a file read last week ({titles:?})");
    let i = &l.items[0];
    assert!(i.removable && i.state == State::Warn && i.how == "moved to the trash" && i.detail == "~/Videos" && i.stamp.is_some());
    assert!(matches!(&i.plan, Plan::Trash { path, parent } if path == &w.env.home.join("Videos/big.mkv") && parent == &w.env.home.join("Videos")));
    assert!(l.note.as_deref().unwrap().contains("noatime"));
}

#[tokio::test]
async fn an_old_file_goes_to_the_trash_with_an_undo_and_a_changed_or_read_file_stays() {
    let (w, c) = old_world();
    let l = list_group(Group::Old, &c).await;
    let id = format!("old:{}", w.env.home.join("Videos/big.mkv").display());
    let out = remove_items(&c, &w.ctx, Group::Old, &l, &ids(&[&id]), confirm(&l, &[&id])).await.unwrap();
    assert!(out[0].ok && out[0].trashed, "{out:?}");
    assert!(!w.env.home.join("Videos/big.mkv").exists() && w.env.trash.join("files/big.mkv").exists());
    let ch = w.journal.list(1).remove(0);
    assert!(run_undo_in(&w.ctx, &ch.id, &w.env.home, &w.env.crash_dir).await.unwrap().content.contains("moved back"));
    assert!(w.env.home.join("Videos/big.mkv").exists());
    // the file grows after a new list
    let l = list_group(Group::Old, &c).await;
    use std::io::Write;
    std::fs::OpenOptions::new().append(true).open(w.env.home.join("Videos/big.mkv")).unwrap().write_all(&[1u8; 20_000]).unwrap();
    let out = remove_items(&c, &w.ctx, Group::Old, &l, &ids(&[&id]), confirm(&l, &[&id])).await.unwrap();
    assert!(!out[0].ok && out[0].error.as_deref().unwrap().contains("changed since the list"), "{out:?}");
    // aged again and listed, then the file is opened (read) before the removal
    old(&w.env.home.join("Videos/big.mkv"), 400);
    let l = list_group(Group::Old, &c).await;
    let t = std::fs::FileTimes::new().set_accessed(std::time::SystemTime::now() + std::time::Duration::from_secs(5));
    std::fs::File::open(w.env.home.join("Videos/big.mkv")).unwrap().set_times(t).unwrap();
    let out = remove_items(&c, &w.ctx, Group::Old, &l, &ids(&[&id]), confirm(&l, &[&id])).await.unwrap();
    assert!(!out[0].ok && out[0].error.as_deref().unwrap().contains("read or changed since"), "{out:?}");
    assert!(w.env.home.join("Videos/big.mkv").exists());
}

#[tokio::test]
async fn each_never_touched_class_is_refused_at_removal_even_when_the_list_says_otherwise() {
    let (w, c) = old_world();
    let h = &w.env.home;
    let held = h.join("Videos/read.mkv");
    std::fs::create_dir_all(w.root.join("proc/9")).unwrap();
    std::os::unix::fs::symlink(&held, w.root.join("proc/9/cwd")).unwrap();
    let cases: Vec<(&str, PathBuf)> = vec![
        ("dot folder", h.join(".config/app/huge")),
        ("version-controlled", h.join("proj/data.bin")),
        ("KAgent's own", h.join("kagentdata/models/m.bin")),
        ("a link", h.join("Videos/link.mkv")),
        ("outside the home", w.root.join("outside/target.bin")),
        ("the home itself", h.clone()),
        ("a folder", h.join("Videos")),
        ("a path with ..", h.join("Videos/../.config/app/huge")),
        ("held by a process", held),
    ];
    for (what, p) in cases {
        let parent = p.parent().unwrap().to_path_buf();
        let mut item = Item::new("old:x", "file", "x", 5).plan(State::Warn, Plan::Trash { path: p.clone(), parent });
        item.stamp = None;
        let l = GroupList { items: vec![item], ..Default::default() };
        let out = remove_items(&c, &w.ctx, Group::Old, &l, &ids(&["old:x"]), Confirm { count: 1, bytes: 5 }).await.unwrap();
        assert!(!out[0].ok, "{what}: {out:?}");
    }
    assert!(h.join(".config/app/huge").exists() && h.join("proj/data.bin").exists() && h.join("Videos/link.mkv").exists());
    assert!(!w.env.trash.exists());
}

#[tokio::test]
async fn the_caps_the_time_limit_and_cancel_hold_for_the_file_walks() {
    let w = world();
    for n in 0..205 {
        put(&w.env.home.join(format!("Big/f{n:03}.bin")), 4000);
        old(&w.env.home.join(format!("Big/f{n:03}.bin")), 400);
    }
    let mut c = cx(&w, Fake::new(&[], &[]));
    c.params = Params { days: None, min_mb: Some(0) };
    let l = list_group(Group::Old, &c).await;
    assert_eq!((l.shown, l.found), (200, 205));
    assert!(l.note.as_deref().unwrap().starts_with("more than 200 found: showing the largest 200 of 205"));
    let mut late = c.clone();
    late.budget.deadline = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let l = list_group(Group::Old, &late).await;
    assert!(l.partial && l.partial_reason.as_deref() == Some("time limit"));
    c.budget.cancel.store(true, Ordering::Relaxed);
    let l = list_group(Group::Old, &c).await;
    assert!(l.partial && l.partial_reason.as_deref() == Some("cancelled") && l.items.is_empty());
}
