//! KAgent's models folder by model file and the llama.cpp prompt cache (local-models.md section 13C.6, health.md section 7.2), on a
//! temporary home with no `ollama` (no `ollama list`, no `ollama rm` for these).

use super::remove::{remove_items, Confirm};
use super::tests::*;
use super::*;
use crate::health::tests_fix::{world, World};

fn own_world() -> (World, Cx) {
    let w = world();
    let m = w.env.home.join("models");
    put(&m.join("unsloth/Big-GGUF/Big-00001-of-00002.gguf"), 20_000);
    put(&m.join("unsloth/Big-GGUF/Big-00002-of-00002.gguf"), 10_000);
    put(&m.join("unsloth/Eyes-GGUF/eyes-q4.gguf"), 9_000);
    put(&m.join("unsloth/Eyes-GGUF/mmproj-F16.gguf"), 1_000);
    put(&m.join("trained/coder-v1/coder-v1.gguf"), 7_000);
    put(&m.join("notes/readme.txt"), 100);
    put(&m.join("top.gguf"), 5_000);
    put(&w.root.join("kagent-data/prompt-cache/a.bin"), 3_000);
    let mut c = cx(&w, Fake::new(&[], &[]));
    c.keep.presets = vec![("coder-v1".into(), m.join("trained/coder-v1/coder-v1.gguf")), ("eyes-q4".into(), m.join("unsloth/Eyes-GGUF/eyes-q4.gguf"))];
    c.keep.model_refs = vec!["coder-v1".into()];
    c.keep.prompt_cache = Some(w.root.join("kagent-data/prompt-cache"));
    (w, c)
}

#[tokio::test]
async fn model_files_are_items_a_split_model_is_list_only_a_named_preset_is_in_use_and_the_prompt_cache_is_never_offered() {
    let (_w, c) = own_world();
    let l = list_group(Group::Models, &c).await;
    let eyes = find(&l, "models:own:unsloth/Eyes-GGUF/eyes-q4.gguf");
    assert!(eyes.removable && eyes.how == "moved to the trash" && eyes.bytes >= 9_000, "{eyes:?}");
    let big = find(&l, "models:own:unsloth/Big-GGUF/Big-00001-of-00002.gguf");
    assert!(!big.removable && big.state == State::ListOnly && big.bytes >= 30_000 && big.bytes < 60_000, "the size of both parts: {big:?}");
    assert!(big.warning.as_deref().unwrap().starts_with("a model of 2 parts: remove it on the Local models page"));
    assert!(l.items.iter().all(|i| !i.id.contains("00002-of") && !i.id.contains("mmproj")), "no later shard, no projector as a model");
    let coder = find(&l, "models:own:trained/coder-v1/coder-v1.gguf");
    assert_eq!((coder.state, coder.warning.as_deref()), (State::InUse, Some("in use by KAgent: a model in the settings is coder-v1")));
    assert!(find(&l, "models:own:top.gguf").removable, "a file at the top keeps its id");
    assert!(find(&l, "models:own:notes").removable, "an entry with no model file is one item as before");
    assert!(l.items.iter().all(|i| i.id != "models:own:unsloth" && i.id != "models:own:trained"), "a folder of models is not one item");
    let cache = find(&l, "models:prompt-cache");
    assert!(!cache.removable && cache.state == State::ListOnly && cache.bytes >= 3_000 && cache.warning.as_deref().unwrap().contains("footprint.promptCacheMaxMb"));
    assert!(l.note.as_deref().unwrap_or("").contains("ollama is not installed"), "Ollama's own models still come from ollama list: {:?}", l.note);
}

#[tokio::test]
async fn a_model_file_in_a_subfolder_goes_to_the_trash_and_one_named_since_or_behind_a_link_is_kept() {
    let (w, c) = own_world();
    let l = list_group(Group::Models, &c).await;
    let id = "models:own:unsloth/Eyes-GGUF/eyes-q4.gguf";
    let confirm = |ids: &[&str]| Confirm { count: ids.len(), bytes: ids.iter().map(|i| find(&l, i).bytes).sum() };
    // Named by a setting since the listing: refused at removal.
    let mut named = c.clone();
    named.keep.model_refs.push("eyes-q4".into());
    let out = remove_items(&named, &w.ctx, Group::Models, &l, &[id.to_string()], confirm(&[id])).await.unwrap();
    assert!(!out[0].ok && out[0].error.as_deref().unwrap().contains("in use by KAgent"), "{out:?}");
    // The folder became a link out of the models folder: refused, nothing moved.
    let m = w.env.home.join("models");
    let real = w.root.join("elsewhere");
    std::fs::rename(m.join("unsloth/Eyes-GGUF"), &real).unwrap();
    std::os::unix::fs::symlink(&real, m.join("unsloth/Eyes-GGUF")).unwrap();
    let out = remove_items(&c, &w.ctx, Group::Models, &l, &[id.to_string()], confirm(&[id])).await.unwrap();
    assert!(!out[0].ok, "{out:?}");
    assert!(real.join("eyes-q4.gguf").exists());
    std::fs::remove_file(m.join("unsloth/Eyes-GGUF")).unwrap();
    std::fs::rename(&real, m.join("unsloth/Eyes-GGUF")).unwrap();
    // As listed: moved to the trash, the projector stays.
    let out = remove_items(&c, &w.ctx, Group::Models, &l, &[id.to_string()], confirm(&[id])).await.unwrap();
    assert!(out[0].ok, "{out:?}");
    assert!(!m.join("unsloth/Eyes-GGUF/eyes-q4.gguf").exists() && w.env.trash.join("files/eyes-q4.gguf").exists());
    assert!(m.join("unsloth/Eyes-GGUF/mmproj-F16.gguf").exists());
    // A split model and the prompt cache are never removed here, whatever a client sends.
    for never in ["models:own:unsloth/Big-GGUF/Big-00001-of-00002.gguf", "models:prompt-cache"] {
        let out = remove_items(&c, &w.ctx, Group::Models, &l, &[never.to_string()], confirm(&[never])).await.unwrap();
        assert!(!out[0].ok, "{never}: {out:?}");
    }
    assert!(m.join("unsloth/Big-GGUF/Big-00001-of-00002.gguf").exists() && w.root.join("kagent-data/prompt-cache/a.bin").exists());
}

#[tokio::test]
async fn a_projector_whose_model_is_gone_and_later_shards_whose_first_is_gone_are_listed_as_leftovers() {
    let (w, c) = own_world();
    let m = w.env.home.join("models");
    std::fs::remove_file(m.join("unsloth/Eyes-GGUF/eyes-q4.gguf")).unwrap();
    std::fs::remove_file(m.join("unsloth/Big-GGUF/Big-00001-of-00002.gguf")).unwrap();
    let l = list_group(Group::Models, &c).await;
    let proj = find(&l, "models:own:unsloth/Eyes-GGUF/mmproj-F16.gguf");
    assert!(proj.removable && proj.how == "moved to the trash" && proj.bytes >= 1_000, "{proj:?}");
    let shard = find(&l, "models:own:unsloth/Big-GGUF/Big-00002-of-00002.gguf");
    assert!(shard.removable && shard.bytes >= 10_000, "{shard:?}");
    assert!(l.items.iter().all(|i| i.id != "models:own:unsloth"), "no second item for the folder");
    // Nothing was deleted by listing.
    assert!(m.join("unsloth/Eyes-GGUF/mmproj-F16.gguf").exists() && m.join("unsloth/Big-GGUF/Big-00002-of-00002.gguf").exists());
    // A projector next to a model, and a whole split set, are not leftovers.
    let (_w2, c2) = own_world();
    let l2 = list_group(Group::Models, &c2).await;
    assert!(l2.items.iter().all(|i| !i.id.contains("mmproj") && !i.id.contains("00002-of")), "{:?}", l2.items.iter().map(|i| &i.id).collect::<Vec<_>>());
}
