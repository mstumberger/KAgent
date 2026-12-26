//! The presets of the router from the library and the machine (local-models.md sections 13.2 and 13.3): which files get a section,
//! their ids, what the fit computes for each and the cards matched to the router's devices.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::llama_args::{self, Probed};
use super::catalog::{self, CatalogFile};
use super::presets::{self, ModelPreset};
use super::projector;
use super::router_cards::{self, Device};
use super::{library, placement, LocalModels, Machine};
use kagent_core::models_folder::{ModelsRoot, Want};

const LIST_TIMEOUT: Duration = Duration::from_secs(10);

/// A model of the presets as the provider and the page need it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetRow {
    pub id: String,
    pub path: PathBuf,
    pub roles: Vec<&'static str>,
    pub ctx: u64,
}

/// What a build of the presets gives: the sections, their rows, and the notes for the page.
#[derive(Debug, Clone, Default)]
pub struct Built {
    pub presets: Vec<ModelPreset>,
    pub rows: Vec<PresetRow>,
    pub notes: Vec<String>,
}

impl Built {
    /// A binary without `--mmproj` writes no projector (the write names it in its notes), so no row reads images: the `vision` role goes with it (13C.1).
    pub fn apply_probe(&mut self, have: &[Probed]) {
        if have.iter().any(|(o, _)| *o == llama_args::Opt::Mmproj) {
            return;
        }
        for r in self.rows.iter_mut() {
            r.roles.retain(|x| *x != "vision");
        }
    }
}

/// The size of a model in MB: of a split model, all of its shards next to the first.
pub(crate) fn size_mb(path: &Path) -> u64 {
    let one = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let bytes = match (name.rsplit_once("-00001-of-"), path.parent()) {
        (Some((stem, tail)), Some(dir)) => {
            let of: u32 = tail.trim_end_matches(".gguf").parse().unwrap_or(1);
            (1..=of.max(1)).map(|k| one(&dir.join(format!("{stem}-{k:05}-of-{tail}")))).sum()
        }
        _ => one(path),
    };
    bytes / (1024 * 1024)
}

/// The presets for these files on this machine, each with its stable id (`LocalModels::library_ids`, a later shard has none). A file
/// that is the first file of a llama entry of the list gets the entry's flags and context (local-models.md section 13B.2). Pure but
/// for reading the files' headers and sizes. Every model and projector is admitted by the models folder first (`models-folder.md` section
/// 3): the REAL path goes into the preset, a refused file is a note.
pub fn build(root: &ModelsRoot, found: &[library::Found], ids: &[(String, PathBuf)], machine: &Machine, devices: &[Device], catalog: &[CatalogFile]) -> Built {
    let mut out = Built::default();
    for f in found {
        let Some(id) = ids.iter().find(|(_, p)| *p == f.path).map(|(id, _)| id.clone()) else { continue };
        let model = match root.admit(&f.path, Want::File) {
            Ok(a) => a.real,
            Err(why) => {
                out.notes.push(format!("{} is not in the presets: {why}", f.path.display()));
                continue;
            }
        };
        // A split model is loaded only with all of its shards next to the first (local-models.md section 13B.2).
        let parts = catalog::files(f.path.file_name().and_then(|n| n.to_str()).unwrap_or(""));
        if parts.len() > 1 {
            let have = parts.iter().filter(|n| f.path.parent().is_some_and(|d| found.iter().any(|g| g.path == d.join(n)))).count();
            if have < parts.len() {
                out.notes.push(format!("{} is not in the presets: {have} of {} parts are there", f.path.display(), parts.len()));
                continue;
            }
        }
        let header = match library::header_of(&f.path) {
            Ok(h) => h,
            Err(e) => {
                out.notes.push(format!("{} is not in the presets: {e}", f.path.display()));
                continue;
            }
        };
        let need = placement::need_for_file(size_mb(&f.path));
        let sparse = placement::is_sparse(header.name.as_deref().unwrap_or(""), header.expert_count);
        let place = placement::place(need, &machine.gpus, machine.ram_free_mb, machine.ram_total_mb, sparse);
        if place.class == placement::Class::TooBig {
            out.notes.push(format!("{} is not in the presets: {}", f.path.display(), place.note.unwrap_or_else(|| "it does not fit this machine".into())));
            continue;
        }
        let plan = llama_args::plan(place.class, need, place.gpu_mb, place.ram_mb, &machine.gpus, header.block_count, sparse);
        let cards = match router_cards::cards_for(&plan.split, &machine.gpus, devices) {
            Ok(c) => c,
            Err(why) => {
                if !out.notes.iter().any(|n| n == why) {
                    out.notes.push(why.to_string());
                }
                Default::default()
            }
        };
        let entry = catalog.iter().find(|c| c.path == f.path);
        let ctx = entry.map(|c| c.ctx).unwrap_or_else(|| presets::context_for(header.context_length));
        // Vision only with the projector in the preset (local-models.md section 13C.1).
        let mmproj = match projector::projector_of(&f.path, f.source, &id) {
            projector::Projector::Use(p) => match root.admit(&p, Want::File) {
                Ok(a) => Some(a.real),
                Err(why) => {
                    out.notes.push(format!("{id}: its projector is not offered: {why}"));
                    None
                }
            },
            projector::Projector::Note(n) => {
                if !out.notes.contains(&n) {
                    out.notes.push(n);
                }
                None
            }
            projector::Projector::None => None,
        };
        let mut roles = library::guess_roles(Some(&header), mmproj.is_some());
        if mmproj.is_none() {
            roles.retain(|r| *r != "vision");
        }
        out.rows.push(PresetRow { id: id.clone(), path: f.path.clone(), roles, ctx });
        out.presets.push(ModelPreset { id, model, mmproj, cards, gpu_layers: plan.gpu_layers, cpu_moe: plan.cpu_moe, ctx, jinja: header.has_chat_template, defaults: entry.map(|c| c.defaults.clone()).unwrap_or_default() });
    }
    out
}

/// Tests: the models folder `dir` (a temporary folder), open as the daemon opens it.
#[cfg(test)]
pub(crate) fn test_root(dir: &Path) -> ModelsRoot {
    let places = kagent_core::models_folder::refuse::Places { allow_temp: true, ..Default::default() };
    ModelsRoot::first_sight(dir, &kagent_core::fsperm::Owner::of_this_process(), &places).unwrap().0
}

impl LocalModels {
    /// `llama-server --list-devices` of the installed binary (stdout and stderr together), empty when it fails.
    pub(crate) async fn list_devices(&self, bin: &Path, have: &[Probed]) -> Vec<Device> {
        let Some((_, flag)) = have.iter().find(|(o, _)| *o == llama_args::Opt::ListDevices) else { return Vec::new() };
        let run = kagent_core::footprint::tokio_command(bin).arg(flag).kill_on_drop(true).output();
        match tokio::time::timeout(LIST_TIMEOUT, run).await {
            Ok(Ok(o)) => router_cards::parse_devices(&format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))),
            _ => Vec::new(),
        }
    }

    /// Whether the program that will run is a CUDA build: KAgent's own build by its recorded backend, any other (PATH) by the devices its
    /// `--list-devices` names (`CUDA0`). Nothing else turns on the flags that were measured on CUDA only.
    pub(crate) fn is_cuda_build(&self, bin: &Path, devices: &[Device]) -> bool {
        if self.llama_source(bin) == "kagent" {
            return super::runtime::install::read_installed(&self.llama_layout()).ok().flatten().is_some_and(|i| i.active.backend.cuda_label().is_some());
        }
        devices.iter().any(|d| d.name.starts_with("CUDA"))
    }

    /// The presets of the library on this machine now; none, with the sentence, when the models folder is not ready.
    pub(crate) async fn build_presets(&self, bin: &Path, have: &[Probed]) -> Built {
        let root = match self.models_root() {
            Ok(r) => r,
            Err(u) => return Built { notes: vec![u.to_string()], ..Default::default() },
        };
        let (machine, devices) = (self.machine().await, self.list_devices(bin, have).await);
        let found = self.found();
        let ids = self.library_ids(&found);
        let catalog = self.catalog_files(self.is_cuda_build(bin, &devices));
        let mut built = tokio::task::spawn_blocking(move || build(&root, &found, &ids, &machine, &devices, &catalog)).await.unwrap_or_default();
        built.apply_probe(have);
        built
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::platform::gpu::Gpu;

    const TINY: &[u8] = include_bytes!("fixtures/tiny.gguf");

    /// `build` with the ids a fresh library gives, in the models folder that holds the files.
    fn built(found: &[library::Found], machine: &Machine, devices: &[Device]) -> Built {
        let paths: Vec<PathBuf> = found.iter().filter(|f| !presets::is_later_shard(&f.path)).map(|f| f.path.clone()).collect();
        let ids = super::super::preset_ids::stable_ids(&paths, &mut Default::default());
        build(&test_root(found[0].path.parent().unwrap()), found, &ids.into_iter().zip(paths).collect::<Vec<_>>(), machine, devices, &[])
    }

    fn machine() -> Machine {
        let g = |free| Gpu { name: "NVIDIA GeForce RTX 3060".into(), vram_total_mb: 12288, vram_free_mb: free, source: "nvidia-smi".into() };
        Machine { gpus: vec![g(12000), g(10225)], ram_total_mb: 64000, ram_free_mb: 48000 }
    }

    fn put(dir: &Path, name: &str, len: u64) -> library::Found {
        let p = dir.join(name);
        std::fs::write(&p, TINY).unwrap();
        std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_len(len).unwrap();
        library::Found { path: p, source: library::Source::Downloaded, has_projector: false }
    }

    #[test]
    fn a_split_model_is_one_preset_sized_by_all_its_shards_and_placed_on_both_cards() {
        let dir = tempfile::tempdir().unwrap();
        let gb = 1024 * 1024 * 1024;
        let first = put(dir.path(), "Big-00001-of-00002.gguf", 10 * gb);
        let second = put(dir.path(), "Big-00002-of-00002.gguf", 8 * gb);
        let small = put(dir.path(), "small.gguf", gb);
        let devices = router_cards::parse_devices("  Vulkan0: NVIDIA GeForce RTX 3060 (12288 MiB, 10225 MiB free)\n  Vulkan1: NVIDIA GeForce RTX 3060 (12288 MiB, 12000 MiB free)\n");
        let b = built(&[first, second, small], &machine(), &devices);
        assert_eq!(b.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["big", "small"], "the second shard has no section: {:?}", b.notes);
        let big = &b.presets[0];
        assert_eq!((big.cards.device.clone(), big.cards.split.clone()), (vec!["Vulkan1".to_string(), "Vulkan0".to_string()], Some(vec![54, 46])), "18 GB needs both cards");
        assert_eq!(b.presets[1].cards.device, vec!["Vulkan1".to_string()], "a small one goes on the card with the most free memory");
        assert!(b.notes.is_empty(), "{:?}", b.notes);
        // Without the devices, the server places them and the page is told once.
        let b = built(&[put(dir.path(), "a.gguf", gb), put(dir.path(), "b.gguf", gb)], &machine(), &[]);
        assert!(b.presets.iter().all(|p| p.cards.device.is_empty()));
        assert_eq!(b.notes, vec![router_cards::UNMATCHED.to_string()]);
    }

    #[test]
    fn a_projector_next_to_the_model_is_written_after_it_and_only_then_the_row_reads_images() {
        let dir = tempfile::tempdir().unwrap();
        let gb = 1024 * 1024 * 1024;
        let plain = built(&[put(dir.path(), "eyes.gguf", gb)], &machine(), &[]);
        assert!(plain.presets[0].mmproj.is_none() && !plain.rows[0].roles.contains(&"vision"), "{:?}", plain.rows[0].roles);
        let proj = dir.path().join("mmproj-eyes-f16.gguf");
        std::fs::write(&proj, b"GGUF").unwrap();
        let b = built(&[put(dir.path(), "eyes.gguf", gb)], &machine(), &[]);
        assert_eq!(b.presets[0].mmproj.as_deref(), Some(proj.as_path()));
        assert!(b.rows[0].roles.contains(&"vision"), "{:?}", b.rows[0].roles);
        let text = presets::write(&b.presets, &llama_args::probe(llama_args::tests::RECORDED_HELP)).text;
        let model = format!("model = {}\nmmproj = {}\n", dir.path().join("eyes.gguf").display(), proj.display());
        assert!(text.contains(&model), "the projector right after the model: {text}");
    }

    #[test]
    fn a_projector_through_a_link_out_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let gb = 1024 * 1024 * 1024;
        let root_dir = dir.path().join("models");
        std::fs::create_dir_all(root_dir.join("r")).unwrap();
        let model = put(&root_dir.join("r"), "eyes.gguf", gb);
        // A projector another user could replace is not offered; the model keeps its section without vision.
        let proj = root_dir.join("r/mmproj-eyes-f16.gguf");
        std::fs::write(&proj, b"GGUF").unwrap();
        std::fs::set_permissions(&proj, std::os::unix::fs::PermissionsExt::from_mode(0o666)).unwrap();
        let b = built(std::slice::from_ref(&model), &machine(), &[]);
        assert!(b.presets[0].mmproj.is_none() && !b.rows[0].roles.contains(&"vision"), "{:?}", b.rows[0].roles);
        assert!(b.notes.iter().any(|n| n.contains("its projector is not offered") && n.contains("chmod")), "{:?}", b.notes);
        // A model whose folder is a link out of the models folder gets no section, so neither it nor its projector is written.
        let away = dir.path().join("away");
        std::fs::create_dir_all(&away).unwrap();
        put(&away, "far.gguf", gb);
        std::fs::write(away.join("mmproj-far-f16.gguf"), b"GGUF").unwrap();
        std::os::unix::fs::symlink(&away, root_dir.join("linked")).unwrap();
        let far = library::Found { path: root_dir.join("linked/far.gguf"), source: library::Source::Disk, has_projector: true };
        let b = built(&[model, far], &machine(), &[]);
        let text = presets::write(&b.presets, &llama_args::probe(llama_args::tests::RECORDED_HELP)).text;
        assert!(!text.contains("far.gguf") && !text.contains("away"), "{text}");
        assert!(b.notes.iter().any(|n| n.contains("far.gguf is not in the presets") && n.contains("outside the folder")), "{:?}", b.notes);
    }

    #[test]
    fn a_file_whose_header_cannot_be_read_is_named_and_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("broken.gguf");
        std::fs::write(&p, b"not a model").unwrap();
        let b = built(&[library::Found { path: p, source: library::Source::Disk, has_projector: false }], &machine(), &[]);
        assert!(b.presets.is_empty() && b.notes.len() == 1 && b.notes[0].contains("broken.gguf"), "{:?}", b.notes);
    }
}
