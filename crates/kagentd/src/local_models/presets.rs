//! The presets file of the router (local-models.md section 13.2): one INI section per model of the library, its keys the probed
//! long names of `llama-server` without their dashes. Pure: the caller gives the models and the options the installed binary has.

use std::path::{Path, PathBuf};

use super::llama_args::{Opt, Probed};

/// Where a model goes on the cards: the router's device names (empty: the server's own choice) and the shares for a split.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cards {
    pub device: Vec<String>,
    /// Whole percent per device, in the order of `device` (two or more devices only).
    pub split: Option<Vec<u32>>,
}

/// A model's own defaults beyond what the fit computes (stage B's catalog fills them; empty in stage A).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Defaults {
    pub cache_type_k: Option<String>,
    pub cache_type_v: Option<String>,
    pub threads: Option<u32>,
    pub flash_attn: Option<String>,
    pub override_tensor: Option<String>,
    pub load_mode: Option<String>,
    pub lazy_mode: Option<String>,
    pub batch_size: Option<u32>,
    pub ubatch_size: Option<u32>,
    pub reasoning: Option<String>,
    pub spec_type: Option<String>,
    pub spec_draft_n_max: Option<u32>,
}

/// One section of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPreset {
    pub id: String,
    pub model: PathBuf,
    /// The model's projector (local-models.md section 13C.1): it reads images only with it.
    pub mmproj: Option<PathBuf>,
    pub cards: Cards,
    /// Layers on the cards; `None` is all of them (99).
    pub gpu_layers: Option<u32>,
    /// The experts of this many layers stay on the processor.
    pub cpu_moe: Option<u32>,
    pub ctx: u64,
    pub jinja: bool,
    pub defaults: Defaults,
}

/// The text of the file, and what was left out (each once, in words).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Written {
    pub text: String,
    pub skipped: Vec<String>,
}

/// The context a preset gets: the header's, at most 65536; 8192 when the header has none.
pub fn context_for(header_ctx: Option<u64>) -> u64 {
    header_ctx.filter(|c| *c > 0).map(|c| c.min(65536)).unwrap_or(8192)
}

/// `(part, of)` when the file name ends in a shard suffix `-00001-of-00004.gguf`.
fn shard(name: &str) -> Option<(u32, u32)> {
    let stem = name.strip_suffix(".gguf").or_else(|| name.strip_suffix(".GGUF"))?;
    let (rest, of) = stem.rsplit_once("-of-")?;
    let (_, part) = rest.rsplit_once('-')?;
    let ok = |s: &str| s.len() == 5 && s.chars().all(|c| c.is_ascii_digit());
    (ok(part) && ok(of)).then(|| (part.parse().unwrap_or(0), of.parse().unwrap_or(0)))
}

/// A shard after the first of a split model: the router reads it through the first, it gets no section of its own.
pub fn is_later_shard(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).and_then(shard).is_some_and(|(part, _)| part > 1)
}

/// The id of a file: its name without `.gguf` and without a shard suffix, lower-cased, anything but `a-z 0-9 . _ -` a hyphen.
pub fn model_id(path: &Path) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("model");
    let mut stem = name.strip_suffix(".gguf").or_else(|| name.strip_suffix(".GGUF")).unwrap_or(name);
    if shard(name).is_some() {
        // `<stem>-00001-of-00002`: the part before the last `-<part>-of-<of>`.
        stem = stem.rsplit_once("-of-").and_then(|(r, _)| r.rsplit_once('-')).map(|(r, _)| r).unwrap_or(stem);
    }
    let id: String = stem.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' }).collect();
    if id.is_empty() { "model".into() } else { id }
}

/// The lines of one section, `(option, value)`, in the order of the spec; only those with a value.
fn lines(p: &ModelPreset) -> Vec<(Opt, String)> {
    let mut v: Vec<(Opt, String)> = vec![(Opt::Model, p.model.display().to_string())];
    v.extend(p.mmproj.as_ref().map(|m| (Opt::Mmproj, m.display().to_string())));
    if !p.cards.device.is_empty() {
        v.push((Opt::Device, p.cards.device.join(",")));
        if p.cards.device.len() > 1 {
            v.push((Opt::SplitMode, "layer".into()));
            if let Some(s) = &p.cards.split {
                v.push((Opt::TensorSplit, s.iter().map(u32::to_string).collect::<Vec<_>>().join(",")));
            }
        }
    }
    v.push((Opt::Ngl, p.gpu_layers.unwrap_or(99).to_string()));
    if let Some(n) = p.cpu_moe {
        v.push((Opt::NCpuMoe, n.to_string()));
    }
    if !p.cards.device.is_empty() {
        v.push((Opt::Fit, "off".into()));
    }
    v.push((Opt::Ctx, p.ctx.to_string()));
    let d = &p.defaults;
    let opt = |o: Opt, x: &Option<String>| x.clone().map(|x| (o, x));
    v.extend(opt(Opt::CacheTypeK, &d.cache_type_k));
    v.extend(opt(Opt::CacheTypeV, &d.cache_type_v));
    v.push((Opt::Parallel, "1".into()));
    v.extend(d.threads.map(|t| (Opt::Threads, t.to_string())));
    v.extend(opt(Opt::FlashAttn, &d.flash_attn));
    v.extend(opt(Opt::OverrideTensor, &d.override_tensor));
    v.extend(opt(Opt::LoadMode, &d.load_mode));
    v.extend(opt(Opt::LazyMode, &d.lazy_mode));
    v.extend(d.batch_size.map(|n| (Opt::BatchSize, n.to_string())));
    v.extend(d.ubatch_size.map(|n| (Opt::UbatchSize, n.to_string())));
    v.extend(opt(Opt::Reasoning, &d.reasoning));
    v.extend(opt(Opt::SpecType, &d.spec_type));
    v.extend(d.spec_draft_n_max.map(|n| (Opt::SpecDraftNMax, n.to_string())));
    if p.jinja {
        v.push((Opt::Jinja, "true".into()));
    }
    v
}

/// What in `s` could break out of its line or its section, or be read otherwise by an INI parser (a comment, a quote, trimmed
/// space): the words for the page, or `None` when it is safe.
pub(super) fn unsafe_text(s: &str) -> Option<&'static str> {
    if s.contains(['\n', '\r', '\0']) {
        Some("a line break")
    } else if s.contains(['[', ']']) {
        Some("a bracket")
    } else if s.contains(';') {
        Some("a semicolon")
    } else if s.contains('#') {
        Some("a hash sign")
    } else if s.contains(['"', '\'']) {
        Some("a quote")
    } else if s.contains('\\') {
        Some("a backslash")
    } else if s.trim() != s {
        Some("a space at its start or end")
    } else {
        None
    }
}

/// The file for `presets` with only the options `available` (from `probe`). A model whose path cannot be written safely is left out
/// with the reason; an option the binary lacks is left out of every section and named once.
pub fn write(presets: &[ModelPreset], available: &[Probed]) -> Written {
    let mut out = Written { text: "version = 1\n".into(), skipped: Vec::new() };
    let note = |line: String, skipped: &mut Vec<String>| {
        if !skipped.contains(&line) {
            skipped.push(line);
        }
    };
    for p in presets {
        let path = p.model.display().to_string();
        // A path that is not UTF-8 would be written changed (`display`) and point at no file.
        let not_utf8 = p.model.to_str().is_none().then_some("bytes that are not UTF-8");
        if let Some(what) = not_utf8.or_else(|| unsafe_text(&path)).or_else(|| unsafe_text(&p.id)) {
            note(format!("{} cannot be offered: its path has {what}", path.escape_debug()), &mut out.skipped);
            continue;
        }
        let mut section = format!("\n[{}]\n", p.id);
        let mut whole = true;
        for (o, value) in lines(p) {
            if let Some(what) = unsafe_text(&value) {
                note(format!("{} cannot be offered: its {} has {what}", p.id, o.names()[0]), &mut out.skipped);
                whole = false;
                break;
            }
            match available.iter().find(|(a, _)| *a == o) {
                Some((_, name)) => section.push_str(&format!("{} = {value}\n", Opt::key(name))),
                None if o == Opt::Model => {
                    note("this llama-server has no --model option: no model can be listed".into(), &mut out.skipped);
                    whole = false;
                    break;
                }
                None => note(format!("this llama-server has no {}: {}", o.names()[0], o.cost()), &mut out.skipped),
            }
        }
        if whole {
            out.text.push_str(&section);
        }
    }
    out
}

#[cfg(test)]
#[path = "presets_tests.rs"]
mod tests;
