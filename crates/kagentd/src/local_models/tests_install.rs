//! A llama entry on this machine (local-models.md sections 13B.2 and 13B.4): installed only with every file in the library, a split
//! model with a missing shard has no preset, and remove unloads first, then deletes exactly the entry's files.

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use super::pull::Refusal;
use super::tests::{gpu, rig};
use super::tests_router::{router_rig, STAYS};
use super::{library, router_presets, LocalModels, Machine};

const QWEN4: &str = "unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf";
const IQ2: &str = "unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf";
const IQ2_PRESET: &str = "qwen3.8-27b-ud-iq2_xs";
const TINY: &[u8] = include_bytes!("fixtures/tiny.gguf");

fn place(lm: &LocalModels, name: &str, bytes: &[u8]) -> PathBuf {
    let p = lm.models_dir().join("kagent/hf/unsloth").join(name);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, bytes).unwrap();
    p
}

fn row<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["recommended"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap()
}

#[tokio::test]
async fn installed_is_every_file_in_the_library_and_nothing_is_asked_of_ollama() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let v = r.lm.view().await;
    let q = row(&v, QWEN4);
    assert_eq!((q["engine"].as_str(), q["installed"].as_bool(), q["have"].as_u64(), q["parts"].as_u64(), q["needs"].as_str()), (Some("llama"), Some(false), Some(0), Some(2), Some("2 x 12 GB")));
    assert_eq!((q["repo"].as_str(), q["file"].as_str(), q["downloadable"].as_bool()), (Some("unsloth/Qwen4-35B-A3B-GGUF"), Some("UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"), Some(true)));
    assert_eq!(q["files"].as_array().unwrap().len(), 2);
    assert_eq!(q["recommendedFor"], serde_json::json!([]), "a llama entry is never recommended");
    place(&r.lm, "Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf", b"one");
    let v = r.lm.view().await;
    assert_eq!((row(&v, QWEN4)["installed"].as_bool(), row(&v, QWEN4)["have"].as_u64()), (Some(false), Some(1)), "one shard of two is incomplete");
    place(&r.lm, "Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf", b"two");
    let v = r.lm.view().await;
    assert_eq!((row(&v, QWEN4)["installed"].as_bool(), row(&v, QWEN4)["have"].as_u64()), (Some(true), Some(2)));
    // The pull route is Ollama's: a llama entry is refused in words, and Ollama is never asked.
    let e = r.lm.pull(QWEN4).await.unwrap_err();
    assert!(matches!(&e, Refusal::Invalid(m) if m.contains("not through Ollama")), "{e:?}");
}

#[test]
fn a_split_model_with_a_missing_shard_gets_no_preset_and_a_note() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("Big-00001-of-00002.gguf");
    std::fs::write(&first, TINY).unwrap();
    let found = vec![library::Found { path: first.clone(), source: library::Source::Downloaded, has_projector: false }];
    let g = kagent_core::platform::gpu::Gpu { name: "NVIDIA GeForce RTX 3060".into(), vram_total_mb: 12288, vram_free_mb: 12000, source: "nvidia-smi".into() };
    let machine = Machine { gpus: vec![g], ram_total_mb: 64000, ram_free_mb: 48000 };
    let b = router_presets::build(&router_presets::test_root(dir.path()), &found, &[("big".into(), first.clone())], &machine, &[], &[]);
    assert!(b.presets.is_empty());
    assert_eq!(b.notes, vec![format!("{} is not in the presets: 1 of 2 parts are there", first.display())]);
}

#[tokio::test]
async fn remove_unloads_from_the_router_first_then_deletes_the_file() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &[IQ2_PRESET], Duration::ZERO).await;
    let p = place(&r.lm, "Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf", TINY);
    r.lm.record_checked(&p, "ab");
    r.lm.ensure_router().await.unwrap();
    fake.inner.lock().unwrap().models.insert(IQ2_PRESET.into(), "loaded".into());
    let wrong = r.lm.remove_catalog(IQ2, 7).await.unwrap_err();
    assert!(matches!(&wrong, Refusal::Conflict(m) if m.contains("look at the page again")), "{wrong:?}");
    // Named by a setting: refused, nothing unloaded.
    r.settings.write().unwrap().chat_model = format!("local::{IQ2_PRESET}");
    let used = r.lm.remove_catalog(IQ2, 0).await.unwrap_err();
    assert!(matches!(&used, Refusal::Conflict(m) if m.contains("chatModel")), "{used:?}");
    assert!(!fake.seen().iter().any(|(w, _)| w.contains("unload")));
    r.settings.write().unwrap().chat_model.clear();
    r.lm.remove_catalog(IQ2, 0).await.unwrap();
    assert!(fake.seen().iter().any(|(w, _)| w == "POST /models/unload wait=1"), "{:?}", fake.seen());
    assert_eq!(fake.status(IQ2_PRESET).as_deref(), Some("unloaded"));
    assert!(!p.exists() && !p.parent().unwrap().exists(), "the file and the folder the download made are gone");
    assert!(r.lm.models_dir().exists(), "the models folder stays");
    assert!(r.lm.known_files().is_empty(), "the deleted file left the lookup");
    let again = r.lm.remove_catalog(IQ2, 0).await.unwrap_err();
    assert!(matches!(again, Refusal::Missing(_)));
    r.lm.stop_router().await;
}

#[tokio::test]
async fn a_failed_unload_stops_the_removal_and_not_running_is_fine() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &[IQ2_PRESET], Duration::ZERO).await;
    let p = place(&r.lm, "Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf", TINY);
    r.lm.ensure_router().await.unwrap();
    fake.inner.lock().unwrap().fail_unload = true;
    let e = r.lm.remove_catalog(IQ2, 0).await.unwrap_err();
    assert!(matches!(&e, Refusal::Upstream(m) if m.contains("could not be unloaded") && m.contains("nothing was deleted")), "{e:?}");
    assert!(p.exists(), "nothing was deleted");
    fake.inner.lock().unwrap().fail_unload = false;
    // Not loaded: the router answers "model is not running", which is fine.
    r.lm.remove_catalog(IQ2, 0).await.unwrap();
    assert!(!p.exists());
    r.lm.stop_router().await;
}

#[tokio::test]
async fn remove_deletes_only_the_entrys_files_and_a_shared_shard_keeps_the_other_model() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let one = place(&r.lm, "Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf", b"first shard");
    let two = place(&r.lm, "Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf", b"shared shard");
    // Another quantisation's second shard is a hard link to the same data; a part file and another file sit in the folder too.
    let other = one.parent().unwrap().join("Qwen4-35B-A3B-UD-Q4_K_XL-00002-of-00002.gguf");
    std::fs::hard_link(&two, &other).unwrap();
    let part = place(&r.lm, "Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-UD-Q4_K_XL-00001-of-00002.gguf.part", b"coming");
    let note = place(&r.lm, "Qwen4-35B-A3B-GGUF/notes.gguf", b"mine");
    let ino = std::fs::metadata(&other).unwrap().ino();
    r.lm.record_checked(&two, "aa");
    r.lm.record_checked(&other, "aa");
    // A file of the same name added from disk is not the entry's (added from a folder inside the models folder: models-folder.md section 3).
    let away = r.lm.models_dir().join("away");
    std::fs::create_dir_all(&away).unwrap();
    let added = away.join("Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf");
    std::fs::write(&added, b"elsewhere").unwrap();
    r.lm.add_from_disk(&added.to_string_lossy()).unwrap();
    r.lm.remove_catalog(QWEN4, 0).await.unwrap();
    assert!(!one.exists() && !two.exists());
    assert_eq!(std::fs::read(&other).unwrap(), b"shared shard", "the other model keeps its shard");
    assert_eq!(std::fs::metadata(&other).unwrap().ino(), ino);
    assert!(part.exists() && note.exists() && added.exists(), "never by a pattern, never a file added from disk");
    let known = r.lm.known_files();
    assert_eq!(known.iter().map(|k| k.path.clone()).collect::<Vec<_>>(), vec![other.clone()], "only the deleted names left the lookup");
    // An Ollama id and an unknown id are refused.
    assert!(matches!(r.lm.remove_catalog("gemma3:4b", 0).await.unwrap_err(), Refusal::Invalid(_)));
    assert!(matches!(r.lm.remove_catalog("../x/y.gguf", 0).await.unwrap_err(), Refusal::Invalid(_)));
}

const IQ2_PLACE: &str = "Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf";

#[tokio::test]
async fn a_link_at_the_files_place_is_refused_whole_and_its_target_stays() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let away = tempfile::tempdir().unwrap();
    let target = away.path().join("mine.gguf");
    std::fs::write(&target, TINY).unwrap();
    let p = r.lm.models_dir().join("kagent/hf/unsloth").join(IQ2_PLACE);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&target, &p).unwrap();
    let e = r.lm.remove_catalog(IQ2, 0).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("reached through a link") && m.contains("nothing was deleted")), "{e:?}");
    assert!(target.exists() && std::fs::symlink_metadata(&p).is_ok(), "neither the link nor its target is touched");
}

#[tokio::test]
async fn a_folder_on_the_way_that_links_out_is_refused_whole_and_the_files_stay() {
    let r = rig(gpu(12288, 12000), 64000).await;
    // One shard sits in the models folder; the folder of the other model's files is a link to a folder outside.
    let one = place(&r.lm, "Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf", b"first");
    let away = tempfile::tempdir().unwrap();
    std::fs::write(away.path().join("Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf"), b"second").unwrap();
    let folder = r.lm.models_dir().join("kagent/hf/unsloth/Qwen4-35B-A3B-GGUF");
    std::fs::rename(&folder, away.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(away.path(), &folder).unwrap();
    let e = r.lm.remove_catalog(QWEN4, 0).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("reached through a link")), "{e:?}");
    assert!(away.path().join("Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf").exists(), "the file outside the models folder stays");
    assert!(!one.exists() && away.path().join("moved").join(one.file_name().unwrap()).exists(), "and the one moved away too");
}

#[tokio::test]
async fn a_place_that_is_not_a_regular_file_refuses_the_whole_removal() {
    let r = rig(gpu(12288, 12000), 64000).await;
    // The first shard is a regular file of the library; at the second place sits a folder, not a file: nothing is deleted.
    let one = place(&r.lm, "Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf", b"first");
    std::fs::create_dir_all(one.parent().unwrap().join("Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf")).unwrap();
    let e = r.lm.remove_catalog(QWEN4, 0).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("not a regular file")), "{e:?}");
    assert!(one.exists(), "the first shard is not deleted when the second cannot be");
}

#[tokio::test]
async fn a_download_of_the_model_or_of_a_shard_it_shares_refuses_the_removal() {
    use super::download::{DlState, DownloadRow};
    let r = rig(gpu(12288, 12000), 64000).await;
    let one = place(&r.lm, "Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf", b"first");
    let two = place(&r.lm, "Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf", b"second");
    r.lm.record_checked(&two, "cd");
    let row = |repo: &str, file: &str, dest: &str, sha: &str| DownloadRow { id: format!("{repo}/{file}"), repo: repo.into(), file: file.into(), dest: dest.into(), size_bytes: 6, sha256: sha.into(), done_bytes: 3, state: DlState::Paused, error: None, url: None, capped: false, transfer: String::new(), blob: None };
    let cases = [
        row("unsloth/Qwen4-35B-A3B-GGUF", "UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf", "/elsewhere", "ab"),
        row("unsloth/Qwen4-35B-A3B-GGUF", "UD-Q4_K_XL/Qwen4-35B-A3B-UD-Q4_K_XL-00002-of-00002.gguf", "/elsewhere", "cd"),
    ];
    for c in cases {
        r.lm.downloads.lock().unwrap().rows = vec![c.clone()];
        let e = r.lm.remove_catalog(QWEN4, 0).await.unwrap_err();
        assert!(matches!(&e, Refusal::Conflict(m) if m.contains("cancel the download first")), "{c:?}: {e:?}");
        assert!(one.exists() && two.exists());
    }
    r.lm.downloads.lock().unwrap().rows.clear();
    r.lm.remove_catalog(QWEN4, 0).await.unwrap();
    assert!(!one.exists() && !two.exists());
}

#[tokio::test]
async fn a_request_in_flight_on_the_loaded_model_refuses_the_removal() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &[IQ2_PRESET], Duration::ZERO).await;
    let p = place(&r.lm, IQ2_PLACE, TINY);
    r.lm.ensure_router().await.unwrap();
    fake.inner.lock().unwrap().models.insert(IQ2_PRESET.into(), "loaded".into());
    let flight = r.lm.router_flight().await.unwrap();
    let e = r.lm.remove_catalog(IQ2, 0).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m == "the model is answering a request; try again when it is done"), "{e:?}");
    assert!(p.exists() && fake.status(IQ2_PRESET).as_deref() == Some("loaded"), "not unloaded, not deleted");
    drop(flight);
    r.lm.remove_catalog(IQ2, 0).await.unwrap();
    assert!(!p.exists());
    r.lm.stop_router().await;
}

#[tokio::test]
async fn a_catalog_model_in_the_old_layout_is_shown_as_the_moves_and_its_install_is_refused() {
    use super::move_root::waiting::IN_OLD_FOLDER;
    let r = rig(gpu(12288, 12000), 64000).await;
    // KAgent's own download of the old layout (`<root>/<author>/<repo>/<file>`, named by shards.json): the Move brings it to kagent/hf.
    let old = r.lm.models_dir().join("unsloth").join(IQ2.trim_start_matches("unsloth/"));
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, TINY).unwrap();
    use sha2::Digest;
    let sha: String = sha2::Sha256::digest(TINY).iter().map(|b| format!("{b:02x}")).collect();
    r.lm.record_checked(&old, &sha);
    let v = r.lm.view().await;
    assert_eq!((row(&v, IQ2)["installed"].as_bool(), row(&v, IQ2)["inOldFolder"].as_str()), (Some(false), old.to_str()), "{}", row(&v, IQ2));
    let (repo, file) = super::catalog::hub_name(IQ2).unwrap();
    let e = r.lm.start_install(repo, file).await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains(IN_OLD_FOLDER) && m.contains("Move from the old folder")), "{e:?}");
    assert!(r.lm.download_rows().is_empty(), "nothing is queued");
    assert!(!r.lm.models_dir().join("kagent/hf").join(IQ2).exists(), "nothing is written at the new place");
    // Another program's file at that place (no record of KAgent's names it) is not the Move's: Install stays.
    std::fs::remove_file(r.lm.dirs.data.join("models/shards.json")).unwrap();
    assert!(row(&r.lm.view().await, IQ2)["inOldFolder"].is_null());
}
