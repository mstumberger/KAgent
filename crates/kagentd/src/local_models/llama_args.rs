//! The arguments of a `llama-server` KAgent starts (local-models.md section 13). The option names are
//! FROM DOCUMENTATION (llama.cpp `tools/server/README.md` and `llama-server --help`); the installed
//! version's `--help` is read for each before it is used, as the coders' adapters probe theirs, and an
//! option the installed version does not know is left out with a word about what that costs. Pure.

use std::path::Path;

use kagent_core::platform::gpu::Gpu;

use super::placement::{Class, OVERHEAD_MB};

/// The options the arguments are made of. `names` are from documentation, the long form first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Opt {
    Model,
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
}

impl Opt {
    pub const ALL: [Opt; 13] = [Opt::Model, Opt::Host, Opt::Port, Opt::Ctx, Opt::Ngl, Opt::NCpuMoe, Opt::TensorSplit, Opt::SplitMode, Opt::MainGpu, Opt::NoWebui, Opt::Alias, Opt::Jinja, Opt::Parallel];

    /// From documentation: the names the option goes by.
    pub fn names(self) -> &'static [&'static str] {
        match self {
            Opt::Model => &["--model", "-m"],
            Opt::Host => &["--host"],
            Opt::Port => &["--port"],
            Opt::Ctx => &["--ctx-size", "-c"],
            Opt::Ngl => &["--n-gpu-layers", "--gpu-layers", "-ngl"],
            Opt::NCpuMoe => &["--n-cpu-moe", "-ncmoe"],
            Opt::TensorSplit => &["--tensor-split", "-ts"],
            Opt::SplitMode => &["--split-mode", "-sm"],
            Opt::MainGpu => &["--main-gpu", "-mg"],
            Opt::NoWebui => &["--no-webui"],
            Opt::Alias => &["--alias", "-a"],
            Opt::Jinja => &["--jinja"],
            Opt::Parallel => &["--parallel", "-np"],
        }
    }

    /// Without these there is no server on loopback to talk to.
    pub fn required(self) -> bool {
        matches!(self, Opt::Model | Opt::Host | Opt::Port)
    }

    /// What it costs when the installed version lacks it.
    fn cost(self) -> &'static str {
        match self {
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
            _ => "it cannot start",
        }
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
    let largest = cards.iter().enumerate().max_by_key(|(_, g)| g.vram_total_mb).map(|(i, _)| i).unwrap_or(0);
    let layers = || Split::Layers(cards.iter().map(|g| g.vram_total_mb.saturating_sub(OVERHEAD_MB).max(1)).collect());
    let split = if cards.len() > 1 && matches!(class, Class::AllCards) { layers() } else if cards.len() > 1 && class == Class::Offload { layers() } else { Split::One(largest) };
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

/// What the server is told.
pub struct Spec<'a> {
    pub model: &'a Path,
    pub port: u16,
    pub context: u64,
    pub alias: &'a str,
    pub has_template: bool,
    pub plan: &'a Plan,
}

#[derive(Debug)]
pub struct Built {
    pub args: Vec<String>,
    /// Options left out, each with what that costs.
    pub skipped: Vec<String>,
}

/// The arguments for `spec` using only the options `available` (from `probe`). `Err` when one that is
/// required is missing.
pub fn build(spec: &Spec<'_>, available: &[Probed]) -> Result<Built, String> {
    let mut args: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut put = |opt: Opt, value: Option<String>, args: &mut Vec<String>| -> Result<(), String> {
        match available.iter().find(|(o, _)| *o == opt).map(|(_, n)| n) {
            Some(name) => {
                args.push(name.to_string());
                args.extend(value);
                Ok(())
            }
            None if opt.required() => Err(format!("this llama-server has no {} option, so KAgent cannot start it", opt.names()[0])),
            None => {
                skipped.push(format!("this llama-server has no {}: {}", opt.names()[0], opt.cost()));
                Ok(())
            }
        }
    };
    put(Opt::Model, Some(spec.model.display().to_string()), &mut args)?;
    put(Opt::Host, Some("127.0.0.1".into()), &mut args)?;
    put(Opt::Port, Some(spec.port.to_string()), &mut args)?;
    put(Opt::Ctx, Some(spec.context.to_string()), &mut args)?;
    put(Opt::Ngl, Some(spec.plan.gpu_layers.map(|n| n.to_string()).unwrap_or_else(|| "999".into())), &mut args)?;
    if let Some(n) = spec.plan.cpu_moe {
        put(Opt::NCpuMoe, Some(n.to_string()), &mut args)?;
    }
    match &spec.plan.split {
        Split::One(i) => {
            put(Opt::SplitMode, Some("none".into()), &mut args)?;
            put(Opt::MainGpu, Some(i.to_string()), &mut args)?;
        }
        Split::Layers(shares) => {
            put(Opt::SplitMode, Some("layer".into()), &mut args)?;
            put(Opt::TensorSplit, Some(shares.iter().map(u64::to_string).collect::<Vec<_>>().join(",")), &mut args)?;
        }
    }
    put(Opt::Alias, Some(spec.alias.to_string()), &mut args)?;
    put(Opt::NoWebui, None, &mut args)?;
    put(Opt::Parallel, Some("1".into()), &mut args)?;
    if spec.has_template {
        put(Opt::Jinja, None, &mut args)?;
    }
    Ok(Built { args, skipped })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Written from the format `llama-server --help` documents (llama.cpp tools/server/README.md): option lines
    /// start with the names, then two spaces and the description. Not recorded from an installed binary.
    pub(crate) const HELP: &str = "----- common params -----\n\n-h,    --help, --usage                   print usage and exit\n--version                               show version and build info\n-m,    --model FNAME                    model path (default: `models/$filename`)\n-c,    --ctx-size N                     size of the prompt context (default: 4096)\n-np,   --parallel N                     number of parallel sequences to decode (default: 1)\n-ngl,  --gpu-layers, --n-gpu-layers N   max. number of layers to store in VRAM\n-sm,   --split-mode {none,layer,row}    how to split the model across multiple GPUs\n-ts,   --tensor-split N0,N1,N2,...      fraction of the model to offload to each GPU\n-mg,   --main-gpu INDEX                 the GPU to use for the model\n-ncmoe, --n-cpu-moe N                   keep the Mixture of Experts (MoE) weights of the first N layers in the CPU\n--host HOST                             ip address to listen (default: 127.0.0.1)\n--port PORT                             port to listen (default: 8080)\n--no-webui                              disable the Web UI\n-a,    --alias STRING                   set alias for model name (to be used by REST API)\n--jinja                                 use jinja template for chat (default: disabled)\n";

    fn cards(sizes: &[u64]) -> Vec<Gpu> {
        sizes.iter().map(|s| Gpu { name: "t".into(), vram_total_mb: *s, vram_free_mb: *s, source: "nvidia-smi".into() }).collect()
    }

    fn spec<'a>(plan: &'a Plan, template: bool) -> Spec<'a> {
        Spec { model: Path::new("/m/a/b/x.gguf"), port: 18080, context: 8192, alias: "x-q4", has_template: template, plan }
    }

    #[test]
    fn the_help_of_the_documented_format_is_read_for_each_option() {
        let have = probe(HELP);
        assert_eq!(have.len(), Opt::ALL.len(), "{have:?}");
        assert!(have.contains(&(Opt::Ngl, "--n-gpu-layers")) && have.contains(&(Opt::NCpuMoe, "--n-cpu-moe")), "the long name is used when the help shows it");
        assert!(help_tokens(HELP).contains(&"-ncmoe".to_string()) && help_tokens(HELP).contains(&"--gpu-layers".to_string()));
        // An older build without the experts option, and without --jinja.
        let old: String = HELP.lines().filter(|l| !l.contains("n-cpu-moe") && !l.contains("--jinja")).collect::<Vec<_>>().join("\n");
        let have = probe(&old);
        assert!(!have.iter().any(|(o, _)| *o == Opt::NCpuMoe || *o == Opt::Jinja) && have.iter().any(|(o, _)| *o == Opt::Ngl));
        assert!(probe("").is_empty() && probe("usage: nothing").is_empty());
        // Words in a description are not options.
        assert!(!probe("-m, --model FNAME  model path\n  a line about --port that is not an option line\n").iter().any(|(o, _)| *o == Opt::Port));
    }

    #[test]
    fn one_card_puts_everything_on_the_largest_card_and_names_it() {
        let c = cards(&[8192, 12288]);
        let p = plan(Class::OneCard, 9000, 9000, 0, &c, Some(48), false);
        assert_eq!(p, Plan { gpu_layers: None, cpu_moe: None, split: Split::One(1) });
        let b = build(&spec(&p, true), &probe(HELP)).unwrap();
        assert_eq!(b.args.join(" "), "--model /m/a/b/x.gguf --host 127.0.0.1 --port 18080 --ctx-size 8192 --n-gpu-layers 999 --split-mode none --main-gpu 1 --alias x-q4 --no-webui --parallel 1 --jinja");
        assert!(b.skipped.is_empty());
    }

    #[test]
    fn all_cards_split_by_layers_in_proportion_to_what_each_can_hold() {
        let c = cards(&[12288, 8192]);
        let p = plan(Class::AllCards, 15000, 15000, 0, &c, None, false);
        assert_eq!(p.split, Split::Layers(vec![11264, 7168]));
        let b = build(&spec(&p, false), &probe(HELP)).unwrap();
        let a = b.args.join(" ");
        assert!(a.contains("--split-mode layer --tensor-split 11264,7168") && !a.contains("--jinja") && !a.contains("--main-gpu") && !a.contains("--n-cpu-moe"), "{a}");
    }

    #[test]
    fn a_sparse_model_with_part_in_ram_keeps_the_experts_of_some_layers_on_the_processor() {
        let c = cards(&[12288]);
        // 30 GB of model, 11 GB on the card and 19 GB in RAM, 48 layers: the experts of 31 layers stay on the processor.
        let p = plan(Class::Offload, 30 * 1024, 11 * 1024, 19 * 1024, &c, Some(48), true);
        assert_eq!((p.gpu_layers, p.cpu_moe), (None, Some(31)));
        let a = build(&spec(&p, false), &probe(HELP)).unwrap().args.join(" ");
        assert!(a.contains("--n-gpu-layers 999") && a.contains("--n-cpu-moe 31"), "{a}");
        // The experts go all to the processor at most, and at least one layer.
        assert_eq!(plan(Class::Offload, 100, 1, 99, &c, Some(10), true).cpu_moe, Some(10));
        assert_eq!(plan(Class::Offload, 1000, 999, 1, &c, Some(10), true).cpu_moe, Some(1));
    }

    #[test]
    fn a_dense_model_with_part_in_ram_puts_as_many_layers_as_fit_on_the_cards() {
        let c = cards(&[12288]);
        let p = plan(Class::Offload, 20 * 1024, 10 * 1024, 10 * 1024, &c, Some(40), false);
        assert_eq!((p.gpu_layers, p.cpu_moe), (Some(20), None));
        let a = build(&spec(&p, false), &probe(HELP)).unwrap().args.join(" ");
        assert!(a.contains("--n-gpu-layers 20") && !a.contains("n-cpu-moe"), "{a}");
        assert_eq!(plan(Class::Cpu, 5000, 0, 5000, &c, None, false).gpu_layers, Some(0));
    }

    #[test]
    fn an_option_the_installed_version_lacks_is_left_out_and_says_what_that_costs() {
        let c = cards(&[12288]);
        let p = plan(Class::Offload, 30 * 1024, 11 * 1024, 19 * 1024, &c, Some(48), true);
        let old: String = HELP.lines().filter(|l| !l.contains("n-cpu-moe")).collect::<Vec<_>>().join("\n");
        let b = build(&spec(&p, false), &probe(&old)).unwrap();
        assert!(!b.args.join(" ").contains("moe"));
        assert_eq!(b.skipped, vec!["this llama-server has no --n-cpu-moe: the experts cannot be put on the processor"]);
        // A short name is used when only it is documented by the installed help.
        let short: String = HELP.replace("--gpu-layers, --n-gpu-layers", "");
        assert!(build(&spec(&p, false), &probe(&short)).unwrap().args.contains(&"-ngl".to_string()));
        // Without a port option there is nothing to start.
        let nope: String = HELP.lines().filter(|l| !l.starts_with("--port")).collect::<Vec<_>>().join("\n");
        assert!(build(&spec(&p, false), &probe(&nope)).unwrap_err().contains("--port"));
    }

    #[test]
    fn the_command_line_never_carries_a_key_and_always_listens_on_loopback() {
        let p = plan(Class::OneCard, 1, 1, 0, &cards(&[8192]), None, false);
        let args = build(&spec(&p, true), &probe(HELP)).unwrap().args;
        assert!(!args.iter().any(|a| a.contains("api-key") || a.contains("key")));
        let at = args.iter().position(|a| a == "--host").unwrap();
        assert_eq!(args[at + 1], "127.0.0.1");
    }
}
