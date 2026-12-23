use super::*;
use crate::local_models::llama_args::probe;
use crate::local_models::llama_args::tests::RECORDED_HELP;

const QWEN4: &str = "/m/unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf";

/// The flags measured best for Qwen4 on two RTX 3060 (plans/llama-cpp-measurements.md, "Winning Qwen4 flags"), as a model row.
fn qwen4() -> ModelPreset {
    ModelPreset {
        id: model_id(Path::new(QWEN4)),
        model: PathBuf::from(QWEN4),
        mmproj: None,
        cards: Cards { device: vec!["Vulkan1".into(), "Vulkan0".into()], split: Some(vec![52, 48]) },
        gpu_layers: None,
        cpu_moe: None,
        ctx: context_for(Some(262144)),
        jinja: true,
        defaults: Defaults {
            cache_type_k: Some("q4_0".into()),
            cache_type_v: Some("q4_0".into()),
            threads: Some(16),
            flash_attn: Some("on".into()),
            override_tensor: Some("per_layer_token_embd=CPU".into()),
            load_mode: Some("none".into()),
            lazy_mode: Some("off".into()),
            ..Default::default()
        },
    }
}

#[test]
fn the_measured_qwen4_section_is_written_byte_for_byte() {
    let w = write(&[qwen4()], &probe(RECORDED_HELP));
    let want = "version = 1\n\n[qwen4-35b-a3b-ud-iq4_xs]\nmodel = /m/unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf\ndevice = Vulkan1,Vulkan0\nsplit-mode = layer\ntensor-split = 52,48\nn-gpu-layers = 99\nfit = off\nctx-size = 65536\ncache-type-k = q4_0\ncache-type-v = q4_0\nparallel = 1\nthreads = 16\nflash-attn = on\noverride-tensor = per_layer_token_embd=CPU\nload-mode = none\nlazy-mode = off\njinja = true\n";
    assert_eq!(w.text, want);
    assert!(w.skipped.is_empty(), "{:?}", w.skipped);
}

#[test]
fn a_one_card_model_without_defaults_gets_the_device_and_the_computed_keys_only() {
    let p = ModelPreset { id: "b".into(), model: "/m/b.gguf".into(), mmproj: None, cards: Cards { device: vec!["Vulkan1".into()], split: None }, gpu_layers: Some(30), cpu_moe: None, ctx: context_for(None), jinja: false, defaults: Defaults::default() };
    let w = write(std::slice::from_ref(&p), &probe(RECORDED_HELP));
    assert_eq!(w.text, "version = 1\n\n[b]\nmodel = /m/b.gguf\ndevice = Vulkan1\nn-gpu-layers = 30\nfit = off\nctx-size = 8192\nparallel = 1\n");
    // Without cards KAgent could match, the server places the model itself: no device, no split, no fit.
    let free = ModelPreset { cards: Cards::default(), cpu_moe: Some(12), ..p };
    let w = write(&[free], &probe(RECORDED_HELP));
    assert_eq!(w.text, "version = 1\n\n[b]\nmodel = /m/b.gguf\nn-gpu-layers = 30\nn-cpu-moe = 12\nctx-size = 8192\nparallel = 1\n");
}

#[test]
fn ids_come_from_the_file_name_without_the_shard_suffix() {
    assert_eq!(model_id(Path::new(QWEN4)), "qwen4-35b-a3b-ud-iq4_xs");
    assert_eq!(model_id(Path::new("/m/Tiny Model+v2.Q4_K_M.gguf")), "tiny-model-v2.q4_k_m");
    assert_eq!(model_id(Path::new("/m/x-00001-of-x.gguf")), "x-00001-of-x", "not a shard suffix");
    assert!(is_later_shard(Path::new("/m/a-00002-of-00002.gguf")) && !is_later_shard(Path::new(QWEN4)) && !is_later_shard(Path::new("/m/a.gguf")));
    assert_eq!(context_for(Some(4096)), 4096);
    assert_eq!(context_for(Some(0)), 8192);
}

#[test]
fn an_option_the_binary_lacks_is_named_once_and_a_path_that_could_break_the_file_is_left_out() {
    let old: String = RECORDED_HELP.lines().filter(|l| !l.contains("--override-tensor") && !l.contains("--fit ")).collect::<Vec<_>>().join("\n");
    let mut two = qwen4();
    two.id = "other".into();
    let w = write(&[qwen4(), two], &probe(&old));
    assert!(!w.text.contains("override-tensor") && !w.text.contains("fit = "), "{}", w.text);
    // In the order of the keys in a section (fit comes before the defaults), each once for both models.
    assert_eq!(w.skipped, vec!["this llama-server has no --fit: the server may change what KAgent set to fit the memory", "this llama-server has no --override-tensor: no tensor is moved to another device"]);
    let bad = ModelPreset { model: "/m/evil\n[x]\nmodel = /etc/passwd.gguf".into(), ..qwen4() };
    let brackets = ModelPreset { model: "/m/[x].gguf".into(), id: "x".into(), ..qwen4() };
    let w = write(&[bad, brackets], &probe(RECORDED_HELP));
    assert_eq!(w.text, "version = 1\n", "nothing of either reached the file");
    assert!(w.skipped[0].ends_with("cannot be offered: its path has a line break") && w.skipped[1] == "/m/[x].gguf cannot be offered: its path has a bracket", "{:?}", w.skipped);
    // What an INI parser could read as a comment, a quote or trimmed space: refused with the character named.
    for (path, what) in [("/m/a;b.gguf", "a semicolon"), ("/m/a#b.gguf", "a hash sign"), ("/m/a\"b.gguf", "a quote"), ("/m/it's.gguf", "a quote"), ("/m/a\\b.gguf", "a backslash"), ("/m/a.gguf\\", "a backslash"), ("/m/a.gguf ", "a space at its start or end"), (" /m/a.gguf", "a space at its start or end")] {
        let w = write(&[ModelPreset { model: path.into(), ..qwen4() }], &probe(RECORDED_HELP));
        assert_eq!(w.text, "version = 1\n", "{path}");
        assert_eq!(w.skipped, vec![format!("{} cannot be offered: its path has {what}", path.escape_debug())]);
    }
    // A path that is not UTF-8 is refused, never written changed.
    let raw = <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"/m/caf\xe9.gguf");
    let w = write(&[ModelPreset { model: raw.into(), ..qwen4() }], &probe(RECORDED_HELP));
    assert_eq!(w.text, "version = 1\n");
    assert!(w.skipped[0].ends_with("cannot be offered: its path has bytes that are not UTF-8"), "{:?}", w.skipped);
    let mut hashed = qwen4();
    hashed.defaults.override_tensor = Some("a=CPU # x".into());
    let w = write(&[hashed], &probe(RECORDED_HELP));
    assert_eq!((w.text.as_str(), w.skipped[0].as_str()), ("version = 1\n", "qwen4-35b-a3b-ud-iq4_xs cannot be offered: its --override-tensor has a hash sign"));
    // A value of the defaults with a line break leaves the whole section out.
    let mut odd = qwen4();
    odd.defaults.override_tensor = Some("a=CPU\n[evil]".into());
    assert_eq!(write(&[odd], &probe(RECORDED_HELP)).text, "version = 1\n");
}

#[test]
fn the_file_never_names_a_key_a_host_or_a_port() {
    let w = write(&[qwen4()], &probe(RECORDED_HELP));
    for word in ["api-key", "host", "port", "alias"] {
        assert!(!w.text.contains(word), "{word}");
    }
}
