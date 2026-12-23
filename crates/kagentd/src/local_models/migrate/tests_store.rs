//! Ollama's store read as data (local-models.md section 13D.1) against the fake store (from documentation, not recorded). Every
//! hostile manifest is refused or skipped with its reason, and nothing is read through a link.

use std::os::unix::fs::symlink;

use serde_json::json;

use super::fake_store::{gguf, layer, FakeStore, CONFIG, MANIFEST};
use super::store::{self, display_name, hex_of, MODEL, PROJECTOR};

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn model<'a>(s: &'a store::Store, name: &str) -> &'a store::StoreModel {
    s.models.iter().find(|m| m.name == name).unwrap_or_else(|| panic!("{name} in {:?}", s.models.iter().map(|m| &m.name).collect::<Vec<_>>()))
}

#[test]
fn the_standard_store_is_read_with_names_shards_and_projectors() {
    let d = tmp();
    let f = FakeStore::new(d.path());
    f.standard();
    let s = store::read(&f.folder).unwrap();
    let names: Vec<&str> = s.models.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, vec!["kagent/mine:latest", "nomic-embed-text:latest", "qwen2.5:7b-instruct", "qwen2.5vl:7b", "qwen4:35b"]);
    assert!(s.models.iter().all(|m| m.cannot.is_none()), "{:?}", s.models.iter().map(|m| &m.cannot).collect::<Vec<_>>());
    let q = model(&s, "qwen2.5:7b-instruct");
    assert_eq!((q.shards.len(), q.projector.is_none(), q.header().unwrap().architecture.as_str(), q.header().unwrap().has_chat_template), (1, true, "qwen2", true));
    let v = model(&s, "qwen2.5vl:7b");
    assert!(v.projector.is_some() && v.more_projectors == 0);
    assert_eq!(s.blobs, std::fs::canonicalize(f.blobs()).unwrap());
    // Ollama's own other files in blobs/ are never models and never read.
    assert!(!s.models.iter().any(|m| m.name.contains("split") || m.name.contains("partial")));
}

#[test]
fn a_split_set_is_ordered_by_its_header_never_by_the_manifest() {
    let d = tmp();
    let f = FakeStore::new(d.path());
    let hexes = f.split("qwen4", "35b", 3, &[2, 0, 1]);
    let s = store::read(&f.folder).unwrap();
    let m = model(&s, "qwen4:35b");
    assert!(m.cannot.is_none(), "{:?}", m.cannot);
    let order: Vec<&str> = m.shards.iter().map(|x| x.blob.hex.as_str()).collect();
    assert_eq!(order, hexes.iter().map(String::as_str).collect::<Vec<_>>(), "shard 1 first, by split.no");
    assert_eq!(m.digest(), hexes[0]);
}

#[test]
fn an_incomplete_or_inconsistent_split_set_is_listed_and_not_moved() {
    let d = tmp();
    let f = FakeStore::new(d.path());
    // One shard of two.
    let one = gguf("qwen3moe", "half", true, Some((0, 2)));
    let h = f.blob(&one);
    f.manifest("manifests", ["registry.ollama.ai", "library", "half", "latest"], vec![layer(MODEL, &h, one.len())], json!({}));
    // Two shards that both say they are the first.
    let (a, b) = (gguf("qwen3moe", "twin a", true, Some((0, 2))), gguf("qwen3moe", "twin b", true, Some((0, 2))));
    let (ha, hb) = (f.blob(&a), f.blob(&b));
    f.manifest("manifests", ["registry.ollama.ai", "library", "twins", "latest"], vec![layer(MODEL, &ha, a.len()), layer(MODEL, &hb, b.len())], json!({}));
    // Two weight layers without split keys, and a set that says three of two.
    let (c, e) = (gguf("llama", "plain c", true, None), gguf("llama", "plain e", true, Some((1, 3))));
    let (hc, he) = (f.blob(&c), f.blob(&e));
    f.manifest("manifests", ["registry.ollama.ai", "library", "plain", "latest"], vec![layer(MODEL, &hc, c.len()), layer(MODEL, &he, e.len())], json!({}));
    let s = store::read(&f.folder).unwrap();
    assert!(model(&s, "half:latest").cannot.as_deref().unwrap().contains("one shard of a split set of 2"));
    for n in ["twins:latest", "plain:latest"] {
        assert!(model(&s, n).cannot.as_deref().unwrap().contains("not one complete split set"), "{n}");
    }
}

#[test]
fn names_follow_the_tags_of_both_trees_and_v2_wins() {
    assert_eq!(display_name("manifests", "registry.ollama.ai", "library", "qwen2.5", "7b"), "qwen2.5:7b");
    assert_eq!(display_name("manifests-v2", "ollama.com", "library", "qwen2.5", "7b"), "qwen2.5:7b");
    assert_eq!(display_name("manifests", "registry.ollama.ai", "huihui_ai", "glm", "latest"), "huihui_ai/glm:latest");
    assert_eq!(display_name("manifests", "hf.co", "unsloth", "Qwen4-GGUF", "Q4"), "hf.co/unsloth/Qwen4-GGUF:Q4");
    assert_eq!(display_name("manifests-v2", "box%3A5000", "me", "m", "t"), "box:5000/me/m:t");
    let d = tmp();
    let f = FakeStore::new(d.path());
    let old = gguf("llama", "old", true, None);
    let new = gguf("llama", "new", true, None);
    let (ho, hn) = (f.blob(&old), f.blob(&new));
    f.manifest("manifests", ["registry.ollama.ai", "library", "m", "1b"], vec![layer(MODEL, &ho, old.len())], json!({}));
    f.manifest("manifests-v2", ["ollama.com", "library", "m", "1b"], vec![layer(MODEL, &hn, new.len())], json!({}));
    let s = store::read(&f.folder).unwrap();
    assert_eq!(s.models.len(), 1);
    assert_eq!(s.models[0].digest(), hn.as_str(), "the manifests-v2 one: Ollama's lookup order");
}

#[test]
fn a_manifest_list_takes_its_llamacpp_child_and_an_mlx_or_safetensors_model_is_not_moved() {
    let d = tmp();
    let f = FakeStore::new(d.path());
    let w = gguf("gemma3", "clean", true, None);
    let h = f.blob(&w);
    let cfg = f.config(json!({}));
    let child = |runner: &str, layers: serde_json::Value| json!({"schemaVersion": 2, "mediaType": MANIFEST, "config": cfg, "layers": layers, "runner": runner, "format": "gguf"});
    let list = json!({"schemaVersion": 2, "mediaType": "application/vnd.ollama.manifest.list.v2+json", "manifests": [child("mlx", json!([])), child("ggml", json!([{"mediaType": MODEL, "digest": "sha256:bad", "size": 1}])), child("llamacpp", json!([layer(MODEL, &h, w.len())]))]});
    f.manifest_bytes("manifests-v2", ["ollama.com", "library", "gemma3", "4b"], &serde_json::to_vec(&list).unwrap());
    let only_mlx = json!({"mediaType": "application/vnd.ollama.manifest.list.v2+json", "manifests": [child("mlx", json!([]))]});
    f.manifest_bytes("manifests-v2", ["ollama.com", "library", "apple", "1b"], &serde_json::to_vec(&only_mlx).unwrap());
    f.manifest("manifests", ["registry.ollama.ai", "library", "mlxone", "1b"], vec![], json!({"runner": "mlx"}));
    f.manifest("manifests", ["registry.ollama.ai", "library", "st", "1b"], vec![layer("application/vnd.ollama.image.tensor", &h, w.len())], json!({"format": "safetensors"}));
    f.manifest("manifests", ["registry.ollama.ai", "library", "odd", "1b"], vec![layer(MODEL, &h, w.len())], json!({"runner": "turbo; rm -rf"}));
    let s = store::read(&f.folder).unwrap();
    let g = model(&s, "gemma3:4b");
    assert!(g.cannot.is_none() && g.digest() == h, "{:?}", g.cannot);
    assert!(model(&s, "apple:1b").cannot.as_deref().unwrap().contains("no GGUF child"));
    assert!(model(&s, "mlxone:1b").cannot.as_deref().unwrap().contains("mlx is not a GGUF model"));
    assert!(model(&s, "st:1b").cannot.as_deref().unwrap().contains("safetensors is not GGUF"));
    assert!(model(&s, "odd:1b").cannot.as_deref().unwrap().contains("is not a GGUF model llama.cpp reads"), "an unknown runner is not guessed");
}

#[test]
fn a_digest_is_validated_and_the_blob_path_is_built_from_its_hex_only() {
    assert_eq!(hex_of(&format!("sha256:{}", "a".repeat(64))), Some("a".repeat(64).as_str()));
    for bad in ["sha256:../../../../etc/passwd", &format!("sha256:{}", "A".repeat(64)), &format!("sha256-{}", "a".repeat(64)), &format!("sha256:{}/x", "a".repeat(62)), "md5:abc", ""] {
        assert!(hex_of(bad).is_none(), "{bad}");
    }
    let d = tmp();
    let f = FakeStore::new(d.path());
    let w = gguf("llama", "x", true, None);
    let h = f.blob(&w);
    let up = json!([{"mediaType": MODEL, "digest": "sha256:../../../secret", "size": 3}]);
    let m = json!({"mediaType": MANIFEST, "config": f.config(json!({})), "layers": up});
    f.manifest_bytes("manifests", ["registry.ollama.ai", "library", "up", "1b"], &serde_json::to_vec(&m).unwrap());
    f.manifest("manifests", ["registry.ollama.ai", "library", "upper", "1b"], vec![layer(MODEL, &h.to_uppercase(), w.len())], json!({}));
    std::fs::write(d.path().join("secret"), b"not a blob").unwrap();
    let s = store::read(&f.folder).unwrap();
    for n in ["up:1b", "upper:1b"] {
        assert!(model(&s, n).cannot.as_deref().unwrap().contains("not sha256:<64 lower-case hex>"), "{n}");
    }
}

#[test]
fn links_are_never_followed_a_manifest_or_a_blob_that_is_a_link_is_refused() {
    let d = tmp();
    let f = FakeStore::new(d.path());
    let hex = f.simple("good", "1b", "llama", true);
    // A manifest that is a link to a real one.
    let real = f.folder.join("manifests/registry.ollama.ai/library/good/1b");
    let dir = f.folder.join("manifests/registry.ollama.ai/library/linked");
    std::fs::create_dir_all(&dir).unwrap();
    symlink(&real, dir.join("1b")).unwrap();
    // A model folder that is a link.
    symlink(f.folder.join("manifests/registry.ollama.ai/library/good"), f.folder.join("manifests/registry.ollama.ai/library/viafolder")).unwrap();
    // A blob that is a link to a file outside the store.
    let outside = d.path().join("outside.gguf");
    let w = gguf("llama", "outside", true, None);
    std::fs::write(&outside, &w).unwrap();
    let fake_hex = super::fake_store::sha(&w);
    symlink(&outside, f.blobs().join(format!("sha256-{fake_hex}"))).unwrap();
    f.manifest("manifests", ["registry.ollama.ai", "library", "escape", "1b"], vec![layer(MODEL, &fake_hex, w.len())], json!({}));
    let s = store::read(&f.folder).unwrap();
    assert!(model(&s, "good:1b").cannot.is_none() && model(&s, "good:1b").digest() == hex);
    assert!(!s.models.iter().any(|m| m.name.starts_with("linked") || m.name.starts_with("viafolder")), "{:?}", s.models.iter().map(|m| &m.name).collect::<Vec<_>>());
    assert!(s.notes.iter().any(|n| n.contains("linked/1b is a link")) && s.notes.iter().any(|n| n.contains("viafolder is a link")), "{:?}", s.notes);
    assert!(model(&s, "escape:1b").cannot.as_deref().unwrap().contains("not a regular file"), "{:?}", model(&s, "escape:1b").cannot);
    // The folder itself, or its blobs, as a link: refused whole.
    let alias = d.path().join("alias");
    symlink(&f.folder, &alias).unwrap();
    assert!(store::read(&alias).unwrap_err().contains("is a link: type the folder it points to"));
    assert!(store::read(std::path::Path::new("relative/models")).unwrap_err().contains("not an absolute path"));
    assert!(store::read(&d.path().join("none")).unwrap_err().contains("no Ollama models folder"));
    let d2 = tmp();
    let f2 = FakeStore::new(d2.path());
    std::fs::remove_dir(f2.blobs()).unwrap();
    symlink(f.blobs(), f2.blobs()).unwrap();
    assert!(store::read(&f2.folder).unwrap_err().contains("is not a folder (a link?)"));
}

#[test]
fn an_oversize_manifest_65_layers_a_wrong_size_and_an_odd_layer_are_refused() {
    let d = tmp();
    let f = FakeStore::new(d.path());
    let w = gguf("llama", "w", true, None);
    let h = f.blob(&w);
    let mut big = serde_json::to_vec(&json!({"mediaType": MANIFEST, "layers": []})).unwrap();
    big.extend(vec![b' '; 70 * 1024]);
    f.manifest_bytes("manifests", ["registry.ollama.ai", "library", "big", "1b"], &big);
    let many: Vec<_> = (0..65).map(|_| layer("application/vnd.ollama.image.license", &h, w.len())).collect();
    f.manifest("manifests", ["registry.ollama.ai", "library", "many", "1b"], many, json!({}));
    f.manifest("manifests", ["registry.ollama.ai", "library", "size", "1b"], vec![layer(MODEL, &h, w.len() + 1)], json!({}));
    f.manifest("manifests", ["registry.ollama.ai", "library", "lora", "1b"], vec![layer(MODEL, &h, w.len()), layer("application/vnd.ollama.image.adapter", &h, w.len())], json!({}));
    f.manifest("manifests", ["registry.ollama.ai", "library", "draft", "1b"], vec![layer(MODEL, &h, w.len()), layer("application/vnd.ollama.image.draft", &h, w.len())], json!({}));
    f.manifest("manifests", ["registry.ollama.ai", "library", "missing", "1b"], vec![layer(MODEL, &"e".repeat(64), 10)], json!({}));
    f.manifest("manifests", ["registry.ollama.ai", "library", "notgguf", "1b"], vec![layer(MODEL, &f.blob(b"PK zip"), 6)], json!({}));
    let remote = json!({"mediaType": MANIFEST, "config": f.config(json!({"remote_host": "https://ollama.com"})), "layers": []});
    f.manifest_bytes("manifests", ["registry.ollama.ai", "library", "cloud", "1b"], &serde_json::to_vec(&remote).unwrap());
    let s = store::read(&f.folder).unwrap();
    let why = |n: &str| model(&s, n).cannot.clone().unwrap_or_default();
    assert!(why("big:1b").contains("over 64 KB"));
    assert!(why("many:1b").contains("more than 64 layers"));
    assert!(why("size:1b").contains("the manifest says"));
    assert!(why("lora:1b").contains("a layer of type application/vnd.ollama.image.adapter"));
    assert!(why("draft:1b").contains("application/vnd.ollama.image.draft"));
    assert!(why("missing:1b").contains("is missing"));
    assert!(why("notgguf:1b").contains("not a GGUF llama.cpp reads"));
    assert!(why("cloud:1b").contains("no weights on this machine"));
    let _ = (CONFIG, PROJECTOR);
}

#[test]
fn odd_names_and_the_wrong_depth_are_skipped_with_a_note() {
    use std::os::unix::ffi::OsStrExt;
    let d = tmp();
    let f = FakeStore::new(d.path());
    f.simple("fine", "1b", "llama", true);
    let lib = f.folder.join("manifests/registry.ollama.ai/library");
    std::fs::create_dir_all(lib.join(std::ffi::OsStr::from_bytes(b"bad\xffname"))).unwrap();
    std::fs::create_dir_all(lib.join("ctl\u{7}x")).unwrap();
    std::fs::create_dir_all(lib.join(".hidden")).unwrap();
    std::fs::create_dir_all(lib.join("x".repeat(201))).unwrap();
    // Depth 5: the tag is a folder with a file in it.
    std::fs::create_dir_all(lib.join("deep/1b")).unwrap();
    std::fs::write(lib.join("deep/1b/extra"), b"{}").unwrap();
    // A file where a folder should be.
    std::fs::write(f.folder.join("manifests/registry.ollama.ai/stray"), b"{}").unwrap();
    let s = store::read(&f.folder).unwrap();
    assert_eq!(s.models.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), vec!["fine:1b"]);
    let notes = s.notes.join("\n");
    for want in ["is not UTF-8", "\"ctlx\" in the manifest folders is not a plain name", "\".hidden\"", "deep/1b is not where a manifest is", "stray is not where a manifest is"] {
        assert!(notes.contains(want), "{want} in {notes}");
    }
    assert_eq!(notes.matches("is not a plain name").count(), 3, "{notes}");
}

#[test]
fn a_second_projector_is_named_and_the_first_is_used() {
    let d = tmp();
    let f = FakeStore::new(d.path());
    let w = gguf("qwen25vl", "w", true, None);
    let (p1, p2) = (gguf("clip", "p1", false, None), gguf("clip", "p2", false, None));
    let (hw, h1, h2) = (f.blob(&w), f.blob(&p1), f.blob(&p2));
    f.manifest("manifests", ["registry.ollama.ai", "library", "two", "1b"], vec![layer(MODEL, &hw, w.len()), layer(PROJECTOR, &h1, p1.len()), layer(PROJECTOR, &h2, p2.len())], json!({}));
    let s = store::read(&f.folder).unwrap();
    let m = model(&s, "two:1b");
    assert_eq!((m.projector.as_ref().unwrap().hex.as_str(), m.more_projectors), (h1.as_str(), 1));
}

#[test]
fn reading_the_store_changes_nothing_in_it() {
    let d = tmp();
    let f = FakeStore::new(d.path());
    f.standard();
    let before = f.snapshot();
    store::read(&f.folder).unwrap();
    assert_eq!(f.snapshot(), before);
}
