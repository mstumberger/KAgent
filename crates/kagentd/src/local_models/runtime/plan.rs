//! The dry run of the setup (local-models.md section 13F.9): what would be fetched, from where, how big, where it goes, and what is
//! written, with the id of exactly that plan. Reading it changes nothing. The id is the only thing an apply carries: the tag is
//! remembered here (`Offer`), the backend is chosen again on fresh facts and the archives' sizes and digests are read again, and the apply
//! refuses when the id differs (13F.12 conditions 1 and 2).

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::choose::choose;
use super::release::{self, Asset};
use super::{install, pins, Backend, Offer};
use crate::local_models::download::MB;
use crate::local_models::pull::{Outcome, Refusal};
use crate::local_models::{library, Disk, LocalModels};

/// The host the archives come from, said on the page before the click (the API and the redirect host are `api.github.com` and
/// `release-assets.githubusercontent.com`).
pub const SOURCE_HOST: &str = "github.com";

/// What a plan is made of; `plan_id` is the hash of the parts that decide what is fetched and where it goes.
pub struct Computed {
    pub tag: String,
    pub backend: Backend,
    pub assets: Vec<Asset>,
    pub plan_id: String,
    pub json: Value,
    pub stop: Option<String>,
}

/// SHA-256 (hex) of what decides the setup: the tag, the backend, each archive's name, size and digest, and the folder.
pub fn plan_id(tag: &str, backend: Backend, assets: &[Asset], folder: &str) -> String {
    let core = json!({"tag": tag, "backend": backend.id(), "assets": assets.iter().map(|a| json!([a.name, a.size, a.sha256])).collect::<Vec<_>>(), "folder": folder});
    Sha256::digest(core.to_string().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

impl LocalModels {
    /// Where the release's files are: `github.com`, or a test's loopback host.
    pub(crate) fn files_base(&self) -> String {
        self.setup.files_base.lock().unwrap().clone().unwrap_or_else(|| release::FILES.to_string())
    }

    /// The archives of `tag` for `backend`: the shipped pins, or the release API's size and digest (one request).
    pub(crate) async fn setup_assets(&self, tag: &str, backend: Backend) -> Result<(Vec<Asset>, bool), String> {
        let files = self.files_base();
        match pins::pinned(tag, backend, &files) {
            Some(a) => Ok((a, true)),
            None => release::fetch(&self.llama_files, tag, backend, &files).await.map(|a| (a, false)),
        }
    }

    /// The plan for `tag` on this machine now. A machine the setup cannot serve gives `stop` (words) and no plan id.
    pub(crate) async fn setup_compute(&self, tag: &str) -> Outcome<Computed> {
        if !release::valid_tag(tag) {
            return Err(Refusal::Invalid("that is not a build of llama.cpp (a tag is b and up to six digits)".into()));
        }
        let facts = self.setup_facts().await;
        let layout = self.llama_layout();
        let free = match &self.disk {
            Disk::Fixed(v) => *v,
            Disk::Probe => library::free_mb_at(&self.dirs.data).await,
        };
        let choice = match choose(&facts) {
            Ok(c) => c,
            Err(stop) => return Ok(self.no_plan(tag, stop, free)),
        };
        let (assets, pinned) = self.setup_assets(tag, choice.backend).await.map_err(Refusal::Upstream)?;
        let folder = layout.build_dir(tag, choice.backend).map(|p| p.display().to_string()).unwrap_or_default();
        let total: u64 = assets.iter().map(|a| a.size).sum();
        let needed = (total * 3).div_ceil(MB);
        let stop = if !facts.tar {
            Some("the program `tar` is not installed: install it from your distribution, then press Refresh. KAgent installs nothing.".to_string())
        } else if free.is_some_and(|f| f < needed) {
            Some(format!("there is not enough room on the disk: {needed} MB are needed (the archives, what they unpack to, and a margin) and {} MB are free", free.unwrap_or(0)))
        } else {
            None
        };
        let plan_id = plan_id(tag, choice.backend, &assets, &folder);
        let (foreign, _) = self.foreign_view().await;
        let held = super::machine::held_mb(&foreign);
        let graphics_free = self.graphics_free_mb().await;
        let load_test_note = (held > 0).then(|| format!("Another llama-server holds {} of graphics memory and {} are free now. KAgent leaves it alone. The install completes; the load test afterwards is skipped, and the report says so, when its model needs more than the free memory.", super::detect::gb(held), super::detect::gb(graphics_free)));
        let active = install::read_installed(&layout).ok().flatten().map(|i| json!({"tag": i.active.tag, "backend": i.active.backend}));
        let rows: Vec<Value> = assets.iter().map(|a| json!({"name": a.name, "size": a.size, "sizeMb": a.size.div_ceil(MB), "sha256": a.sha256})).collect();
        let json = json!({
            "tag": tag, "pinned": pinned,
            "digestNote": (!pinned).then_some("digest from GitHub, not pinned by KAgent"),
            "backend": choice.backend, "why": choice.why, "stop": stop,
            "assets": rows, "host": SOURCE_HOST, "folder": folder, "staging": layout.staging().display().to_string(),
            "diskNeededMb": needed, "diskFreeMb": free,
            "writes": ["the archives, in the staging folder, deleted after the install", "the unpacked build in its own folder", "installed.json, the record of the build"],
            "foreign": foreign, "foreignHeldMb": held, "graphicsFreeMb": graphics_free, "loadTestNote": load_test_note,
            "foreignNote": "A llama-server that is not KAgent's is left alone: KAgent never stops, changes or asks it anything. Stop it yourself with the command shown if its graphics memory is needed.",
            "active": active,
            "planId": if stop.is_none() { json!(plan_id) } else { Value::Null },
        });
        Ok(Computed { tag: tag.into(), backend: choice.backend, assets, plan_id, json, stop })
    }

    fn no_plan(&self, tag: &str, stop: String, free: Option<u64>) -> Computed {
        let json = json!({"tag": tag, "pinned": tag == pins::PINNED, "backend": null, "why": null, "stop": stop, "assets": [], "host": SOURCE_HOST, "folder": null, "diskNeededMb": null, "diskFreeMb": free, "writes": [], "foreign": [], "foreignHeldMb": 0, "graphicsFreeMb": null, "loadTestNote": null, "foreignNote": null, "active": null, "planId": null, "digestNote": null});
        Computed { tag: tag.into(), backend: Backend::Cpu, assets: Vec::new(), plan_id: String::new(), json, stop: Some(stop) }
    }

    /// `GET /api/local-models/runtime/setup?tag=`: the pinned build, a tag (read from GitHub), or `newest` (the newest build GitHub lists).
    /// The plan is remembered so that an apply can name it by its id.
    pub async fn setup_dry_run(&self, tag: Option<&str>) -> Outcome<Value> {
        let tag = match tag.filter(|t| !t.is_empty()) {
            None => pins::PINNED.to_string(),
            Some("newest") => release::newest(&self.llama_files).await.map_err(Refusal::Upstream)?,
            Some(t) => t.to_string(),
        };
        let c = self.setup_compute(&tag).await?;
        if c.stop.is_none() {
            let mut offers = self.setup.offers.lock().unwrap();
            offers.retain(|o| o.plan_id != c.plan_id);
            offers.push(Offer { plan_id: c.plan_id.clone(), tag: c.tag.clone() });
            let excess = offers.len().saturating_sub(8);
            offers.drain(..excess);
        }
        Ok(c.json)
    }
}
