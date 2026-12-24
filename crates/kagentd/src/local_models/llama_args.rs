//! The arguments of a `llama-server` KAgent starts (local-models.md section 13). The option names are
//! FROM DOCUMENTATION (llama.cpp `tools/server/README.md` and `llama-server --help`); the installed
//! version's `--help` is read for each before it is used, as the coders' adapters probe theirs, and an
//! option the installed version does not know is left out with a word about what that costs. Pure.

use std::path::Path;

use kagent_core::platform::gpu::Gpu;

use super::placement::{Class, OVERHEAD_MB};

/// The options of `llama-server` KAgent uses: the router's own and the keys of a model's preset (local-models.md section 13).
/// `names` are from documentation and checked against the recorded `--help` of b13435 (`fixtures/llama-server-help-b13435.txt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Opt {
    Model,
    Mmproj,
    Host,
    Port,
    Ctx,
    Ngl,
    NCpuMoe,
    TensorSplit,
    SplitMode,
    MainGpu,
    NoWebui,
    Alias,
    Jinja,
    Parallel,
    Device,
    Fit,
    CacheTypeK,
    CacheTypeV,
    Threads,
    FlashAttn,
    OverrideTensor,
    LoadMode,
    LazyMode,
    BatchSize,
    UbatchSize,
    Reasoning,
    SpecType,
    SpecDraftNMax,
    ModelsPreset,
    ApiKeyFile,
    ModelsMemoryMargin,
    SleepIdleSeconds,
    CacheDisk,
    ListDevices,
    Offline,
}

impl Opt {
    pub const ALL: [Opt; 35] = [
        Opt::Model, Opt::Mmproj, Opt::Host, Opt::Port, Opt::Ctx, Opt::Ngl, Opt::NCpuMoe, Opt::TensorSplit, Opt::SplitMode, Opt::MainGpu, Opt::NoWebui, Opt::Alias, Opt::Jinja, Opt::Parallel,
        Opt::Device, Opt::Fit, Opt::CacheTypeK, Opt::CacheTypeV, Opt::Threads, Opt::FlashAttn, Opt::OverrideTensor, Opt::LoadMode, Opt::LazyMode, Opt::BatchSize, Opt::UbatchSize, Opt::Reasoning, Opt::SpecType, Opt::SpecDraftNMax,
        Opt::ModelsPreset, Opt::ApiKeyFile, Opt::ModelsMemoryMargin, Opt::SleepIdleSeconds, Opt::CacheDisk, Opt::ListDevices, Opt::Offline,
    ];

    /// From documentation: the names the option goes by, the long one first.
    pub fn names(self) -> &'static [&'static str] {
        match self {
            Opt::Model => &["--model", "-m"],
            Opt::Mmproj => &["--mmproj", "-mm"],
            Opt::Host => &["--host"],
            Opt::Port => &["--port"],
            Opt::Ctx => &["--ctx-size", "-c"],
            Opt::Ngl => &["--n-gpu-layers", "--gpu-layers", "-ngl"],
            Opt::NCpuMoe => &["--n-cpu-moe", "-ncmoe"],
            Opt::TensorSplit => &["--tensor-split", "-ts"],
            Opt::SplitMode => &["--split-mode", "-sm"],
            Opt::MainGpu => &["--main-gpu", "-mg"],
            Opt::NoWebui => &["--no-webui", "--no-ui"],
            Opt::Alias => &["--alias", "-a"],
            Opt::Jinja => &["--jinja"],
            Opt::Parallel => &["--parallel", "-np"],
            Opt::Device => &["--device", "-dev"],
            Opt::Fit => &["--fit", "-fit"],
            Opt::CacheTypeK => &["--cache-type-k", "-ctk"],
            Opt::CacheTypeV => &["--cache-type-v", "-ctv"],
            Opt::Threads => &["--threads", "-t"],
            Opt::FlashAttn => &["--flash-attn", "-fa"],
            Opt::OverrideTensor => &["--override-tensor", "-ot"],
            Opt::LoadMode => &["--load-mode", "-lm"],
            Opt::LazyMode => &["--lazy-mode", "-lzm"],
            Opt::BatchSize => &["--batch-size", "-b"],
            Opt::UbatchSize => &["--ubatch-size", "-ub"],
            Opt::Reasoning => &["--reasoning", "-rea"],
            Opt::SpecType => &["--spec-type"],
            Opt::SpecDraftNMax => &["--spec-draft-n-max"],
            Opt::ModelsPreset => &["--models-preset"],
            Opt::ApiKeyFile => &["--api-key-file"],
            Opt::ModelsMemoryMargin => &["--models-memory-margin"],
            Opt::SleepIdleSeconds => &["--sleep-idle-seconds"],
            Opt::CacheDisk => &["--cache-disk", "-cdisk"],
            Opt::ListDevices => &["--list-devices"],
            Opt::Offline => &["--offline"],
        }
    }

    /// Without these there is no router on loopback that keeps its key off the command line.
    pub fn required(self) -> bool {
        matches!(self, Opt::ModelsPreset | Opt::Host | Opt::Port | Opt::ApiKeyFile)
    }

    /// What it costs when the installed version lacks it.
    pub fn cost(self) -> &'static str {
        match self {
            Opt::Mmproj => "a model's projector is not loaded, it cannot read images",
            Opt::Ctx => "the context length is the server's own default",
            Opt::Ngl => "the layers on the graphics cards are the server's own choice",
            Opt::NCpuMoe => "the experts cannot be put on the processor",
            Opt::TensorSplit => "the split across cards is the server's own",
            Opt::SplitMode => "one card cannot be chosen, nor layers split by KAgent",
            Opt::MainGpu => "the main card cannot be chosen",
            Opt::NoWebui => "the server's web page is on (loopback only)",
            Opt::Alias => "the model has the file's name as its id",
            Opt::Jinja => "the chat template of the file may not be used for tools",
            Opt::Parallel => "the server may keep several slots in memory",
            Opt::Device => "the cards are the server's own choice",
            Opt::Fit => "the server may change what KAgent set to fit the memory",
            Opt::CacheTypeK | Opt::CacheTypeV => "the context cache keeps the server's own type",
            Opt::Threads => "the processor threads are the server's own choice",
            Opt::FlashAttn => "flash attention is the server's own choice",
            Opt::OverrideTensor => "no tensor is moved to another device",
            Opt::LoadMode | Opt::LazyMode => "the model is read the server's own way",
            Opt::BatchSize | Opt::UbatchSize => "the batch sizes are the server's own choice",
            Opt::Reasoning => "thinking is the chat template's own choice",
            Opt::SpecType | Opt::SpecDraftNMax => "no speculative decoding",
            Opt::ModelsMemoryMargin => "a model that does not fit next to another fails instead of unloading it",
            Opt::SleepIdleSeconds => "an idle model keeps the cards' memory until it is unloaded",
            Opt::CacheDisk => "a switch of models loses the prompt cache",
            Opt::ListDevices => "the cards cannot be matched to the server's devices",
            Opt::Offline => "the router could reach the network for a model it does not have",
            _ => "it cannot start",
        }
    }

    /// The key of a presets file: the name the help showed, without its dashes (local-models.md section 13.2).
    pub fn key(name: &str) -> &str {
        name.trim_start_matches('-')
    }
}

/// The options of `llama-server --help` output: every `-x` / `--xx` token that starts an option line.
pub fn help_tokens(help: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in help.lines() {
        let t = line.trim_start();
        if !t.starts_with('-') {
            continue;
        }
        // `-ngl,  --gpu-layers, --n-gpu-layers N   description`: the names, then the placeholder or the
        // description; the first word that is not a name ends the line's names.
        for tok in t.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()) {
            if tok.starts_with('-') && tok.len() > 1 && tok[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                out.push(tok.to_string());
            } else {
                break;
            }
        }
    }
    out
}

/// An option the installed version has, and the documented name its help shows for it (the long one first).
pub type Probed = (Opt, &'static str);

/// The options this version of `llama-server` has.
pub fn probe(help: &str) -> Vec<Probed> {
    let tokens = help_tokens(help);
    Opt::ALL.into_iter().filter_map(|o| o.names().iter().find(|n| tokens.iter().any(|t| t == *n)).map(|n| (o, *n))).collect()
}

/// What the arguments put where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Layers on the cards: `None` is all of them (`999`).
    pub gpu_layers: Option<u32>,
    /// The experts of this many layers stay on the processor.
    pub cpu_moe: Option<u32>,
    pub split: Split,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Split {
    /// One card (its index), the others unused.
    One(usize),
    /// By layers across all cards, in these proportions.
    Layers(Vec<u64>),
}

/// The layers and cards for a model of `need_mb` placed as `class` (local-models.md section 8).
pub fn plan(class: Class, need_mb: u64, gpu_mb: u64, ram_mb: u64, cards: &[Gpu], blocks: Option<u64>, sparse: bool) -> Plan {
    // One card: the one with the most free memory (the first of equals), not the largest: two equal cards differ by the desktop.
    let largest = cards.iter().enumerate().fold(None::<(usize, u64)>, |best, (i, g)| match best {
        Some((_, f)) if f >= g.vram_free_mb => best,
        _ => Some((i, g.vram_free_mb)),
    }).map(|(i, _)| i).unwrap_or(0);
    let layers = || Split::Layers(cards.iter().map(|g| g.vram_total_mb.saturating_sub(OVERHEAD_MB).max(1)).collect());
    let split = if cards.len() > 1 && (matches!(class, Class::AllCards) || class == Class::Offload) { layers() } else { Split::One(largest) };
    let blocks = blocks.filter(|b| *b > 0).unwrap_or(48);
    match class {
        Class::Cpu | Class::TooBig => Plan { gpu_layers: Some(0), cpu_moe: None, split: Split::One(0) },
        Class::OneCard | Class::AllCards => Plan { gpu_layers: None, cpu_moe: None, split },
        Class::Offload if sparse => {
            let n = (blocks * ram_mb).div_ceil(need_mb.max(1)).clamp(1, blocks);
            Plan { gpu_layers: None, cpu_moe: Some(n as u32), split }
        }
        Class::Offload => Plan { gpu_layers: Some(((blocks * gpu_mb) / need_mb.max(1)).clamp(1, blocks) as u32), cpu_moe: None, split },
    }
}

/// What the router is told (local-models.md section 13.4).
pub struct RouterSpec<'a> {
    pub presets: &'a Path,
    pub port: u16,
    pub key_file: &'a Path,
    pub sleep_secs: u64,
    pub cache_dir: &'a Path,
}

/// The memory to keep free per card, MiB: the router unloads the other model first instead of failing (500 worked, observed).
pub const MEMORY_MARGIN_MB: u32 = 500;

#[derive(Debug)]
pub struct Built {
    pub args: Vec<String>,
    /// Options left out, each with what that costs.
    pub skipped: Vec<String>,
}

/// The router's command line with only the options `available` (from `probe`). `Err` when one it cannot run without is missing.
/// Never a key (only the key file's path), never an address other than loopback.
pub fn router_args(spec: &RouterSpec<'_>, available: &[Probed]) -> Result<Built, String> {
    let mut args: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut put = |opt: Opt, value: Option<String>, args: &mut Vec<String>| -> Result<(), String> {
        match available.iter().find(|(o, _)| *o == opt).map(|(_, n)| n) {
            Some(name) => {
                args.push(name.to_string());
                args.extend(value);
                Ok(())
            }
            None if opt.required() => Err(format!("this llama-server has no {} option, so KAgent cannot run it as a router", opt.names()[0])),
            None => {
                skipped.push(format!("this llama-server has no {}: {}", opt.names()[0], opt.cost()));
                Ok(())
            }
        }
    };
    put(Opt::ModelsPreset, Some(spec.presets.display().to_string()), &mut args)?;
    put(Opt::Host, Some("127.0.0.1".into()), &mut args)?;
    put(Opt::Port, Some(spec.port.to_string()), &mut args)?;
    put(Opt::ApiKeyFile, Some(spec.key_file.display().to_string()), &mut args)?;
    put(Opt::ModelsMemoryMargin, Some(MEMORY_MARGIN_MB.to_string()), &mut args)?;
    put(Opt::SleepIdleSeconds, Some(spec.sleep_secs.max(1).to_string()), &mut args)?;
    put(Opt::CacheDisk, Some(spec.cache_dir.display().to_string()), &mut args)?;
    put(Opt::NoWebui, None, &mut args)?;
    // No model from the network or a cache (models-folder.md section 3): only the presets of admitted files.
    put(Opt::Offline, None, &mut args)?;
    Ok(Built { args, skipped })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// RECORDED: `llama-server --help` of llama.cpp b13435 (Vulkan release), 2026-12-18, trailing spaces removed.
    pub(crate) const RECORDED_HELP: &str = include_str!("fixtures/llama-server-help-b13435.txt");

    fn cards(sizes: &[u64]) -> Vec<Gpu> {
        sizes.iter().map(|s| Gpu { name: "t".into(), vram_total_mb: *s, vram_free_mb: *s, source: "nvidia-smi".into() }).collect()
    }

    fn spec<'a>() -> RouterSpec<'a> {
        RouterSpec { presets: Path::new("/d/models/presets.ini"), port: 41000, key_file: Path::new("/d/models/router.key"), sleep_secs: 600, cache_dir: Path::new("/d/prompt-cache") }
    }

    #[test]
    fn the_recorded_help_of_b13435_has_every_option_under_its_long_name() {
        let have = probe(RECORDED_HELP);
        let missing: Vec<_> = Opt::ALL.iter().filter(|o| !have.iter().any(|(h, _)| h == *o)).collect();
        assert!(missing.is_empty(), "{missing:?}");
        for (o, name) in &have {
            assert_eq!(*name, o.names()[0], "{o:?} goes by its long name");
        }
        assert_eq!(Opt::key("--n-gpu-layers"), "n-gpu-layers");
        assert_eq!(Opt::key("-ngl"), "ngl");
        // Words in a description are not options; an older build without an option is read as such.
        assert!(!probe("-m, --model FNAME  model path\n  a line about --port that is not an option line\n").iter().any(|(o, _)| *o == Opt::Port));
        let old: String = RECORDED_HELP.lines().filter(|l| !l.contains("--n-cpu-moe")).collect::<Vec<_>>().join("\n");
        assert!(!probe(&old).iter().any(|(o, _)| *o == Opt::NCpuMoe));
        assert!(probe("").is_empty());
        let short: String = RECORDED_HELP.replace("--gpu-layers, --n-gpu-layers", "");
        assert!(probe(&short).contains(&(Opt::Ngl, "-ngl")), "a short name when only it is shown");
    }

    #[test]
    fn the_router_runs_on_loopback_with_a_key_file_a_margin_idle_sleep_and_the_disk_cache() {
        let b = router_args(&spec(), &probe(RECORDED_HELP)).unwrap();
        assert_eq!(b.args.join(" "), "--models-preset /d/models/presets.ini --host 127.0.0.1 --port 41000 --api-key-file /d/models/router.key --models-memory-margin 500 --sleep-idle-seconds 600 --cache-disk /d/prompt-cache --no-webui --offline");
        assert!(b.skipped.is_empty());
        assert!(!b.args.iter().any(|a| a == "--api-key" || a.contains("0.0.0.0")), "never the key itself, never every address");
    }

    #[test]
    fn a_router_option_the_binary_lacks_is_left_out_or_stops_the_start() {
        let old: String = RECORDED_HELP.lines().filter(|l| !l.contains("--cache-disk ") && !l.contains("--sleep-idle-seconds")).collect::<Vec<_>>().join("\n");
        let b = router_args(&spec(), &probe(&old)).unwrap();
        assert!(!b.args.join(" ").contains("cache-disk") && !b.args.join(" ").contains("sleep-idle"));
        assert_eq!(b.skipped, vec!["this llama-server has no --sleep-idle-seconds: an idle model keeps the cards' memory until it is unloaded", "this llama-server has no --cache-disk: a switch of models loses the prompt cache"]);
        let no_offline: String = RECORDED_HELP.lines().filter(|l| !l.starts_with("--offline")).collect::<Vec<_>>().join("\n");
        let b = router_args(&spec(), &probe(&no_offline)).unwrap();
        assert!(!b.args.iter().any(|a| a == "--offline"), "{:?}", b.args);
        assert_eq!(b.skipped, vec!["this llama-server has no --offline: the router could reach the network for a model it does not have"]);
        let no_key: String = RECORDED_HELP.lines().filter(|l| !l.contains("--api-key-file")).collect::<Vec<_>>().join("\n");
        assert!(router_args(&spec(), &probe(&no_key)).unwrap_err().contains("--api-key-file"));
    }

    #[test]
    fn one_card_is_the_one_with_the_most_free_memory() {
        let c = cards(&[8192, 12288]);
        assert_eq!(plan(Class::OneCard, 9000, 9000, 0, &c, Some(48), false), Plan { gpu_layers: None, cpu_moe: None, split: Split::One(1) });
        let mut two = cards(&[12288, 12288]);
        two[0].vram_free_mb = 10225;
        assert_eq!(plan(Class::OneCard, 9000, 9000, 0, &two, None, false).split, Split::One(1), "the desktop's card has less free");
    }

    #[test]
    fn all_cards_split_by_layers_in_proportion_to_what_each_can_hold() {
        let p = plan(Class::AllCards, 15000, 15000, 0, &cards(&[12288, 8192]), None, false);
        assert_eq!(p, Plan { gpu_layers: None, cpu_moe: None, split: Split::Layers(vec![11264, 7168]) });
    }

    #[test]
    fn a_sparse_model_with_part_in_ram_keeps_the_experts_of_some_layers_on_the_processor() {
        let c = cards(&[12288]);
        // 30 GB of model, 11 GB on the card and 19 GB in RAM, 48 layers: the experts of 31 layers stay on the processor.
        let p = plan(Class::Offload, 30 * 1024, 11 * 1024, 19 * 1024, &c, Some(48), true);
        assert_eq!((p.gpu_layers, p.cpu_moe), (None, Some(31)));
        assert_eq!(plan(Class::Offload, 100, 1, 99, &c, Some(10), true).cpu_moe, Some(10));
        assert_eq!(plan(Class::Offload, 1000, 999, 1, &c, Some(10), true).cpu_moe, Some(1));
    }

    #[test]
    fn a_dense_model_with_part_in_ram_puts_as_many_layers_as_fit_on_the_cards() {
        let c = cards(&[12288]);
        let p = plan(Class::Offload, 20 * 1024, 10 * 1024, 10 * 1024, &c, Some(40), false);
        assert_eq!((p.gpu_layers, p.cpu_moe), (Some(20), None));
        assert_eq!(plan(Class::Cpu, 5000, 0, 5000, &c, None, false).gpu_layers, Some(0));
    }
}
