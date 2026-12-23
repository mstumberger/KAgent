//! The llama entries of the shipped list (local-models.md section 13B.1): the check, the files of a split model, and the flags that
//! reach the presets.

use std::path::{Path, PathBuf};

use kagent_core::platform::gpu::Gpu;

use super::*;
use crate::local_models::fit::{shipped, Entry};
use crate::local_models::llama_args::probe;
use crate::local_models::llama_args::tests::RECORDED_HELP;
use crate::local_models::presets::{self, Cards, ModelPreset};
use crate::local_models::{router_presets, Machine};

const QWEN4: &str = "unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf";

fn qwen4() -> Entry {
    shipped().into_iter().find(|e| e.id == QWEN4).expect("the Qwen4 entry is shipped")
}

#[test]
fn the_shipped_llama_entries_pass_the_check_and_qwen4_comes_first() {
    let all: Vec<Entry> = serde_json::from_str::<serde_json::Value>(include_str!("../../../../config/local-models.json")).unwrap()["models"].as_array().unwrap().iter().map(|v| serde_json::from_value(v.clone()).unwrap()).collect();
    assert_eq!(all.len(), shipped().len(), "no shipped entry is left out by the check");
    let llama: Vec<&Entry> = all.iter().filter(|e| e.is_llama()).collect();
    assert!(llama.len() >= 2);
    assert_eq!(llama[0].id, QWEN4, "Qwen4 is the first llama entry");
    for e in &llama {
        assert_eq!(check(e), Ok(()), "{}", e.id);
        assert!(!e.downloadable(), "{}: a llama entry is never pulled through Ollama", e.id);
    }
    let q = qwen4();
    assert_eq!((q.context, q.needs.as_deref(), q.tools), (65536, Some("2 x 12 GB"), true));
    assert_eq!(q.flags_for(true).spec_type.as_deref(), Some("draft-mtp"), "measured on CUDA: speculative decoding is on for Qwen4 in a CUDA build (plan 1.2 step 6)");
    assert_eq!(q.flags_for(false).spec_type, None, "and off everywhere else");
}

#[test]
fn the_id_is_the_repository_and_the_file_and_a_split_model_is_all_its_shards() {
    assert_eq!(hub_name(QWEN4), Some(("unsloth/Qwen4-35B-A3B-GGUF", "UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf")));
    assert_eq!(hub_name("a/b"), None);
    assert_eq!(hub_name("a//x.gguf"), None);
    assert_eq!(files("UD-IQ4_XS/M-00001-of-00002.gguf"), vec!["UD-IQ4_XS/M-00001-of-00002.gguf", "UD-IQ4_XS/M-00002-of-00002.gguf"]);
    assert_eq!(files("M.gguf"), vec!["M.gguf"]);
    let d = dests(Path::new("/m"), "unsloth/Qwen4-35B-A3B-GGUF", "UD-IQ4_XS/M-00001-of-00002.gguf").unwrap();
    assert_eq!(d, vec![PathBuf::from("/m/kagent/hf/unsloth/Qwen4-35B-A3B-GGUF/M-00001-of-00002.gguf"), PathBuf::from("/m/kagent/hf/unsloth/Qwen4-35B-A3B-GGUF/M-00002-of-00002.gguf")]);
}

#[test]
fn a_hostile_entry_is_refused() {
    let base = qwen4();
    let with = |f: &dyn Fn(&mut Entry)| {
        let mut e = base.clone();
        f(&mut e);
        check(&e)
    };
    assert_eq!(with(&|_| {}), Ok(()));
    for id in ["../x/M.gguf", "a/../M.gguf", "a/b/../M.gguf", "a/b/.hidden.gguf", "a/b/M.txt", "a/b c/M.gguf", "a/b/M;rm.gguf", "a/b/M-00002-of-00002.gguf", "a/b", "a/b/x\nM.gguf"] {
        assert!(with(&|e| e.id = id.into()).is_err(), "{id:?}");
    }
    for v in ["q4_0; rm", "q4 0", "q4_0\n[x]", "a#b", "\"q\"", "x".repeat(65).as_str()] {
        assert!(with(&|e| e.flags.as_mut().unwrap().cache_type_k = Some(v.into())).is_err(), "{v:?}");
    }
    assert!(with(&|e| e.needs = None).is_err());
    assert!(with(&|e| e.needs = Some("2 x 12 GB; rm".into())).is_err());
    assert!(with(&|e| e.context = 0).is_err());
    assert!(with(&|e| e.context = 1 << 20).is_err());
    let mut ollama = shipped().into_iter().find(|e| e.engine == "ollama").unwrap();
    assert_eq!(check(&ollama), Ok(()));
    ollama.flags = Some(Default::default());
    assert!(check(&ollama).is_err(), "an Ollama entry with flags fails");
    // An unknown flag fails the file.
    assert!(serde_json::from_str::<Flags>(r#"{"device": "Vulkan0"}"#).is_err(), "the cards are never in the catalog");
}

#[test]
fn the_entrys_flags_and_context_write_the_measured_qwen4_section_byte_for_byte() {
    let e = qwen4();
    let path = "/m/unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf";
    let p = ModelPreset { id: presets::model_id(Path::new(path)), model: path.into(), mmproj: None, cards: Cards { device: vec!["Vulkan1".into(), "Vulkan0".into()], split: Some(vec![52, 48]) }, gpu_layers: None, cpu_moe: None, ctx: e.context, jinja: true, defaults: e.flags_for(true).defaults() };
    let w = presets::write(&[p], &probe(RECORDED_HELP));
    let want = "version = 1\n\n[qwen4-35b-a3b-ud-iq4_xs]\nmodel = /m/unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf\ndevice = Vulkan1,Vulkan0\nsplit-mode = layer\ntensor-split = 52,48\nn-gpu-layers = 99\nfit = off\nctx-size = 65536\ncache-type-k = q4_0\ncache-type-v = q4_0\nparallel = 1\nthreads = 16\nflash-attn = on\noverride-tensor = per_layer_token_embd=CPU\nload-mode = none\nlazy-mode = off\nbatch-size = 2048\nubatch-size = 256\nspec-type = draft-mtp\nspec-draft-n-max = 2\njinja = true\n";
    assert_eq!(w.text, want);
}

const TINY: &[u8] = include_bytes!("fixtures/tiny.gguf");

#[test]
fn only_the_file_at_the_entrys_place_gets_its_flags() {
    let dir = tempfile::tempdir().unwrap();
    let place = dir.path().join("unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf");
    let elsewhere = dir.path().join("other/Qwen3.8-27B-UD-IQ2_XS.gguf");
    for p in [&place, &elsewhere] {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, TINY).unwrap();
    }
    let e = shipped().into_iter().find(|e| e.id == "unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-IQ2_XS.gguf").unwrap();
    // A context the tiny file's header does not have (it says 32768, as the entry does), so the entry's is seen to win.
    assert_eq!(library::header_of(&place).unwrap().context_length, Some(e.context));
    let cat = vec![CatalogFile { path: place.clone(), defaults: e.flags_for(false).defaults(), ctx: 20000 }];
    let found: Vec<library::Found> = [&place, &elsewhere].iter().map(|p| library::Found { path: (*p).clone(), source: library::Source::Downloaded, has_projector: false }).collect();
    let ids = vec![("a".to_string(), place.clone()), ("b".to_string(), elsewhere.clone())];
    let g = Gpu { name: "NVIDIA GeForce RTX 3060".into(), vram_total_mb: 12288, vram_free_mb: 12000, source: "nvidia-smi".into() };
    let machine = Machine { gpus: vec![g], ram_total_mb: 64000, ram_free_mb: 48000 };
    let b = router_presets::build(&router_presets::test_root(dir.path()), &found, &ids, &machine, &[], &cat);
    assert_eq!(b.presets.len(), 2, "{:?}", b.notes);
    assert_eq!((b.presets[0].ctx, b.presets[0].defaults.cache_type_k.as_deref(), b.presets[0].defaults.threads), (20000, Some("q8_0"), Some(16)));
    assert_eq!(b.rows[0].ctx, 20000, "the provider's context window is the entry's");
    assert_eq!(b.presets[1].defaults, presets::Defaults::default(), "the same name elsewhere keeps the header's defaults");
    assert_eq!(b.presets[1].ctx, 32768, "and the header's context");
}

/// 13F.9: the batch sizes and the speculation are written only when the installed `llama-server` knows them (the probe), never guessed.
#[test]
fn the_cuda_measured_keys_are_written_only_when_the_server_has_them() {
    let e = qwen4();
    let path = "/m/unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf";
    let mk = || ModelPreset { id: presets::model_id(Path::new(path)), model: path.into(), mmproj: None, cards: Cards { device: vec!["CUDA0".into(), "CUDA1".into()], split: Some(vec![56, 44]) }, gpu_layers: None, cpu_moe: None, ctx: e.context, jinja: true, defaults: e.flags_for(true).defaults() };
    let w = presets::write(&[mk()], &probe(RECORDED_HELP));
    for line in ["batch-size = 2048", "ubatch-size = 256", "spec-type = draft-mtp", "spec-draft-n-max = 2"] {
        assert!(w.text.contains(line), "{line}");
    }
    let old: String = RECORDED_HELP.lines().filter(|l| !l.contains("--batch-size") && !l.contains("--ubatch-size")).collect::<Vec<_>>().join("\n");
    let w = presets::write(&[mk()], &probe(&old));
    assert!(!w.text.contains("batch-size") && w.text.contains("spec-type = draft-mtp"), "{}", w.text);
    assert!(w.skipped.iter().any(|s| s.contains("batch sizes")), "the page is told once: {:?}", w.skipped);
    let mut bad = e.clone();
    bad.flags.as_mut().unwrap().batch_size = Some(0);
    assert!(check(&bad).unwrap_err().contains("batch-size is not between 1 and 65536"));
}

/// S7 of the second review: the flags measured on CUDA (batch sizes and MTP) reach the presets of a CUDA build only; any other build keeps the
/// flags the entry had before (`git show a36d73ed:config/local-models.json`).
#[test]
fn the_cuda_flags_are_in_the_preset_of_a_cuda_build_and_the_old_ones_in_every_other() {
    let e = qwen4();
    let old = Flags { cache_type_k: Some("q4_0".into()), cache_type_v: Some("q4_0".into()), threads: Some(16), flash_attn: Some("on".into()), override_tensor: Some("per_layer_token_embd=CPU".into()), load_mode: Some("none".into()), lazy_mode: Some("off".into()), ..Default::default() };
    assert_eq!(e.flags_for(false), old, "Vulkan and CPU keep exactly the flags of before this branch");
    assert_eq!(e.flags, Some(old.clone()));
    let cuda = e.flags_for(true);
    assert_eq!((cuda.batch_size, cuda.ubatch_size, cuda.spec_type.as_deref(), cuda.spec_draft_n_max), (Some(2048), Some(256), Some("draft-mtp"), Some(2)));
    assert_eq!((cuda.cache_type_k, cuda.threads, cuda.lazy_mode.as_deref()), (old.cache_type_k, old.threads, Some("off")), "the CUDA flags are added to the others, not instead of them");
    // The entry without CUDA flags is the same on every build.
    let small = shipped().into_iter().find(|e| e.id.contains("Qwen3.8-27B")).unwrap();
    assert_eq!(small.flags_for(true), small.flags_for(false));
    // The CUDA flags are checked as data too, and an Ollama entry has none.
    let mut bad = e.clone();
    bad.cuda_flags.as_mut().unwrap().ubatch_size = Some(70_000);
    assert!(check(&bad).unwrap_err().contains("ubatch-size is not between 1 and 65536"));
    bad = e.clone();
    bad.cuda_flags.as_mut().unwrap().spec_type = Some("a\nb".into());
    assert!(check(&bad).is_err());
    let mut ollama = shipped().into_iter().find(|e| e.downloadable()).unwrap();
    ollama.cuda_flags = Some(Default::default());
    assert!(check(&ollama).is_err());
}

/// The same through the presets the router is started with: the file of Qwen4 at the entry's place, on a CUDA build and on a Vulkan one.
#[test]
fn the_presets_of_a_vulkan_build_have_no_batch_sizes_and_no_speculation() {
    let dir = tempfile::tempdir().unwrap();
    let e = qwen4();
    let (repo, file) = hub_name(&e.id).unwrap();
    let places = dests(dir.path(), repo, file).unwrap();
    for p in &places {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, TINY).unwrap();
    }
    let found: Vec<library::Found> = places.iter().map(|p| library::Found { path: p.clone(), source: library::Source::Downloaded, has_projector: false }).collect();
    let ids = vec![("qwen4".to_string(), places[0].clone())];
    let g = Gpu { name: "NVIDIA GeForce RTX 3060".into(), vram_total_mb: 12288, vram_free_mb: 12000, source: "nvidia-smi".into() };
    let machine = Machine { gpus: vec![g], ram_total_mb: 64000, ram_free_mb: 48000 };
    let text = |cuda: bool| {
        let cat = vec![CatalogFile { path: places[0].clone(), defaults: e.flags_for(cuda).defaults(), ctx: e.context }];
        let b = router_presets::build(&router_presets::test_root(dir.path()), &found, &ids, &machine, &[], &cat);
        assert_eq!(b.presets.len(), 1, "{:?}", b.notes);
        presets::write(&b.presets, &probe(RECORDED_HELP)).text
    };
    let (cuda, vulkan) = (text(true), text(false));
    for line in ["batch-size = 2048", "ubatch-size = 256", "spec-type = draft-mtp", "spec-draft-n-max = 2"] {
        assert!(cuda.contains(line) && !vulkan.contains(line), "{line}");
    }
    assert!(vulkan.contains("cache-type-k = q4_0") && vulkan.contains("override-tensor = per_layer_token_embd=CPU") && vulkan.contains("flash-attn = on"));
}

/// Which build is a CUDA one: KAgent's by its recorded backend, a PATH program by the devices it lists.
#[tokio::test]
async fn a_build_is_cuda_by_its_record_or_by_its_devices() {
    use crate::local_models::router_cards::parse_devices;
    use crate::local_models::runtime::install::{write_installed, Build, Installed};
    use crate::local_models::runtime::Backend;
    let r = crate::local_models::tests::rig(None, 8000).await;
    let cuda = parse_devices("CUDA0: NVIDIA GeForce RTX 3060 (11909 MiB, 11673 MiB free)\n");
    let vulkan = parse_devices("Vulkan0: NVIDIA GeForce RTX 3060 (11909 MiB, 11673 MiB free)\n");
    assert!(r.lm.is_cuda_build(Path::new("/usr/bin/llama-server"), &cuda));
    assert!(!r.lm.is_cuda_build(Path::new("/usr/bin/llama-server"), &vulkan) && !r.lm.is_cuda_build(Path::new("/usr/bin/llama-server"), &[]));
    // KAgent's own build: the record, whatever its devices say.
    let layout = r.lm.llama_layout();
    layout.ensure().unwrap();
    let build = |backend| Build { tag: "b13435".into(), backend, sha256s: vec![], installed_at: String::new() };
    let own = layout.builds().join("b13435-vulkan/llama-server");
    write_installed(&layout, &Installed { active: build(Backend::Vulkan), previous: None }).unwrap();
    assert!(!r.lm.is_cuda_build(&own, &cuda));
    write_installed(&layout, &Installed { active: build(Backend::Cuda128), previous: None }).unwrap();
    assert!(r.lm.is_cuda_build(&own, &vulkan));
}
