//! What the Move would do (models-folder.md section 8.1): KAgent's own files outside `<root>/kagent/`, each named by a record of KAgent's
//! (`shards.json`, a `trained.json`, speech `installed.json`, the OCR pins) or lying under the previous folder's `kagent/`, with where it
//! goes, its size, and whether it is a rename or a copy. It reads only. Every source is checked here and again before it is moved: a
//! regular file of its own, reached through no link, inside its base; another program's file is never listed (no record names it).

use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use kagent_core::fsperm::Owner;
use kagent_core::models_folder::{ModelsRoot, Pin, Want};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::journal::{Base, Entry, How, Kind, Step};
use super::walk;
use super::super::shards::{self, Origin};
use super::super::LocalModels;

/// A plan: the files, what is left out and why, and the previous folder's state.
#[derive(Debug, Default)]
pub struct Plan {
    pub files: Vec<Entry>,
    pub skipped: Vec<(PathBuf, String)>,
    pub previous: Option<Value>,
}

impl Plan {
    /// The SHA-256 of the list: the start names the list the owner saw.
    pub fn id(&self) -> String {
        let mut h = Sha256::new();
        for f in &self.files {
            h.update(format!("{}\0{}\0{}\0{:?}\n", f.from.display(), f.to.display(), f.size_bytes, f.how).as_bytes());
        }
        h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
    }

    /// The bytes copied to another file system, and the room they need (each copy's size and 10 %, as the migration).
    pub fn copy_bytes(&self) -> (u64, u64) {
        let copies = self.files.iter().filter(|f| f.how == How::Copy);
        copies.fold((0, 0), |(b, r), f| (b + f.size_bytes, r + super::super::migrate::files::room_for(f.size_bytes)))
    }
}

/// Every part a plain name: no `..`, `.`, root or empty part, no leading dot, no control character.
pub fn plain(rel: &Path) -> bool {
    !rel.as_os_str().is_empty()
        && rel.components().all(|c| match c {
            Component::Normal(n) => n.to_str().is_some_and(|s| !s.starts_with('.') && !s.chars().any(char::is_control)),
            _ => false,
        })
}

struct Builder {
    /// The folder in use (`path`) and its real path: where `<root>/kagent/...` destinations are.
    path: PathBuf,
    real: PathBuf,
    root_dev: u64,
    exdev: bool,
    plan: Plan,
    to_seen: HashSet<PathBuf>,
}

impl Builder {
    fn skip(&mut self, p: &Path, why: impl Into<String>) {
        self.plan.skipped.push((p.to_path_buf(), why.into()));
    }

    /// Add a file whose source passed its checks (`m` is its own metadata), going to `<root>/kagent/<rel_to>`.
    fn add(&mut self, from: &Path, m: &std::fs::Metadata, rel_to: &Path, kind: Kind, base: Base, record: Option<(String, bool)>) {
        if !plain(rel_to) {
            return self.skip(from, "its name is not a plain name");
        }
        let to = self.path.join(kagent_core::models_folder::scan::OWN).join(rel_to);
        if !self.to_seen.insert(to.clone()) {
            return self.skip(from, format!("another file of this Move goes to {}", to.display()));
        }
        let how = if self.exdev || m.dev() != self.root_dev { How::Copy } else { How::Rename };
        let (record_sha256, record_time) = record.map_or((None, false), |(h, t)| (Some(h), t));
        let modified_ns = shards::now_of(from).map(|(_, t)| t).unwrap_or(0);
        self.plan.files.push(Entry { from: from.into(), to, size_bytes: m.len(), modified_ns, dev: m.dev(), ino: m.ino(), how, kind, base, record_sha256, record_time, state: Step::Planned, sha256: None, temp_dev: None, temp_ino: None, why: None });
    }
}

/// A file of the folder in use, reached through a previous folder that holds it (a nested folder): never moved into itself (S3).
fn is_current(b: &Builder, which: Base, p: &Path) -> bool {
    which == Base::Previous && std::fs::canonicalize(p).is_ok_and(|r| r.starts_with(&b.real))
}

/// A source inside the folder `base`: a regular file of its own, admitted by the guard, whose real path is its own (no link on the way).
pub fn checked_in_root(base: &ModelsRoot, path: &Path) -> Result<std::fs::Metadata, String> {
    let m = std::fs::symlink_metadata(path).map_err(|e| format!("it cannot be read ({e})"))?;
    if !m.file_type().is_file() {
        return Err(if m.file_type().is_symlink() { "a link: only regular files are moved".into() } else { "not a regular file".into() });
    }
    let rel = path.strip_prefix(base.path()).or_else(|_| path.strip_prefix(base.real())).map_err(|_| "outside its folder".to_string())?;
    let a = base.admit(path, Want::File).map_err(|r| r.to_string())?;
    if a.real != base.real().join(rel) {
        return Err("it is reached through a link: only files at their own place are moved".into());
    }
    Ok(m)
}

/// A source under KAgent's data folder `base` (`<data>/speech`, `<data>/ocr`): a regular file reached through no link.
pub fn checked_in_data(base: &Path, path: &Path) -> Result<std::fs::Metadata, String> {
    let m = std::fs::symlink_metadata(path).map_err(|e| format!("it cannot be read ({e})"))?;
    if !m.file_type().is_file() {
        return Err(if m.file_type().is_symlink() { "a link: only regular files are moved".into() } else { "not a regular file".into() });
    }
    if !shards::inside(path, base) {
        return Err("it is reached through a link: only files at their own place are moved".into());
    }
    Ok(m)
}

impl LocalModels {
    /// `<data>/models/root.json.previous`: the folder's pin before the last change (written by `after_folder_change`).
    pub(crate) fn previous_pin_file(&self) -> PathBuf {
        self.pin_file().with_file_name(format!("{}.previous", kagent_core::models_folder::PIN_FILE))
    }

    /// The plan against the folder in use (`root`, ready).
    pub(crate) fn move_plan(&self, root: &ModelsRoot) -> Plan {
        self.plan_for(root.path().to_path_buf(), root.real().to_path_buf(), Some(root))
    }

    /// The plan against the default folder that is not made yet (`path`): read only, nothing is made. The folder in use holds nothing
    /// to bring, so only the previous folder and the data folder are read (a refused Hub download still sees them, fix round B).
    pub(crate) fn move_plan_missing(&self, path: &Path) -> Plan {
        self.plan_for(path.to_path_buf(), path.to_path_buf(), None)
    }

    fn plan_for(&self, path: PathBuf, real: PathBuf, root: Option<&ModelsRoot>) -> Plan {
        let root_dev = std::fs::metadata(root.map_or(path.parent().unwrap_or(&path), |r| r.real())).map(|m| m.dev()).unwrap_or(0);
        let exdev = self.moves.cfg.exdev.load(std::sync::atomic::Ordering::SeqCst);
        let mut b = Builder { path, real, root_dev, exdev, plan: Plan::default(), to_seen: HashSet::new() };
        let known: Vec<shards::Known> = self.known_files().into_iter().filter(|k| k.origin != Origin::Foreign).collect();
        if let Some(root) = root {
            old_layout(&mut b, root, Base::Folder, &known);
            trained(&mut b, root, Base::Folder);
        }
        if let Some(prev) = Pin::load(&self.previous_pin_file()) {
            match ModelsRoot::open(&prev.path, &prev, &Owner::of_this_process(), &self.refused_places()) {
                Ok(p) if p.real() == b.real => {}
                Ok(p) => {
                    b.plan.previous = Some(json!({"path": p.path(), "state": "ready", "message": null}));
                    old_layout(&mut b, &p, Base::Previous, &known);
                    trained(&mut b, &p, Base::Previous);
                    kagent_of(&mut b, &p, &known);
                }
                Err(u) => b.plan.previous = Some(json!({"path": prev.path, "state": u.state(), "message": u.to_string()})),
            }
        }
        speech(&mut b, &self.dirs.data.join("speech"));
        let pins = self.moves.cfg.ocr_pins.lock().unwrap().clone().unwrap_or_else(crate::ocr::pins::Pins::real);
        ocr(&mut b, &self.dirs.data.join("ocr"), &pins);
        let cache = self.dirs.data.join("training").join("cache").join("hf");
        if std::fs::symlink_metadata(&cache).is_ok() {
            b.skip(&cache, "the trainer's download cache: not moved, it is downloaded again into the folder when needed");
        }
        b.plan
    }
}

/// The old layout of `base` (`<base>/<author>/<repo>/<file>`, `<base>/from-ollama/<slug>/<file>`) as `shards.json` names it.
fn old_layout(b: &mut Builder, base: &ModelsRoot, which: Base, known: &[shards::Known]) {
    for k in known {
        let Ok(rel) = k.path.strip_prefix(base.path()) else { continue };
        let first = rel.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
        if first == kagent_core::models_folder::scan::OWN || first == "trained" {
            continue; // in the layout already, or a trained model's folder (`trained`)
        }
        if std::fs::symlink_metadata(&k.path).is_err() {
            continue; // a row of a file that is gone
        }
        if shards::now_of(&k.path) != Some((k.size_bytes, k.modified_ns)) {
            b.skip(&k.path, "it changed since KAgent recorded it: not KAgent's file any more");
            continue;
        }
        if rel.components().count() != 3 || !plain(rel) {
            b.skip(&k.path, "not a place of the old layout (<author>/<repo>/<file>)");
            continue;
        }
        if is_current(b, which, &k.path) {
            b.skip(&k.path, "it is inside the models folder in use: not moved");
            continue;
        }
        let (to, kind) = if first == "from-ollama" { (rel.to_path_buf(), Kind::FromOllama) } else { (Path::new("hf").join(rel), Kind::Hf) };
        match checked_in_root(base, &k.path) {
            Ok(m) => b.add(&k.path, &m, &to, kind, which, Some((k.sha256.clone(), true))),
            Err(why) => b.skip(&k.path, why),
        }
    }
}

/// `<base>/trained/<label>/` folders with a `trained.json` of their own: every file in them.
fn trained(b: &mut Builder, base: &ModelsRoot, which: Base) {
    let dir = base.path().join("trained");
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut labels: Vec<_> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    labels.sort();
    for label in labels {
        if !std::fs::symlink_metadata(label.join("trained.json")).is_ok_and(|m| m.file_type().is_file()) {
            continue; // no record of KAgent's: another program's folder
        }
        let w = walk::files(&label, &walk::unfinished);
        for (p, why) in w.skipped {
            b.skip(&p, why);
        }
        for p in w.files {
            let Ok(rel) = p.strip_prefix(&dir) else { continue };
            if is_current(b, which, &p) {
                b.skip(&p, "it is inside the models folder in use: not moved");
                continue;
            }
            match checked_in_root(base, &p) {
                Ok(m) => b.add(&p, &m, &Path::new("trained").join(rel), Kind::Trained, which, None),
                Err(why) => b.skip(&p, why),
            }
        }
    }
}

/// Every file under `<previous>/kagent/`: KAgent's by its place. The trainer's cache stays (a cache full of links).
fn kagent_of(b: &mut Builder, prev: &ModelsRoot, known: &[shards::Known]) {
    let own = prev.path().join(kagent_core::models_folder::scan::OWN);
    let cache = own.join("hf-cache");
    let skip = move |p: &Path| if p == cache { Some("the trainer's download cache: not moved, it is downloaded again into the folder when needed") } else { walk::unfinished(p) };
    let w = walk::files(&own, &skip);
    for (p, why) in w.skipped {
        b.skip(&p, why);
    }
    if w.cut {
        b.skip(&own, "the folder has more entries than the Move reads at once: Move again after this one");
    }
    for p in w.files {
        let Ok(rel) = p.strip_prefix(&own) else { continue };
        if kagent_core::models_folder::marker::is_marker(&Path::new(kagent_core::models_folder::scan::OWN).join(rel)) {
            continue; // the previous folder's own mark stays with it (models-folder.md section 2)
        }
        // A file of the folder in use, reached through a previous folder that holds it: never moved into itself (fix round S3).
        if is_current(b, Base::Previous, &p) {
            b.skip(&p, "it is inside the models folder in use: not moved");
            continue;
        }
        let kind = match rel.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).as_deref() {
            Some("hf") => Kind::Hf,
            Some("from-ollama") => Kind::FromOllama,
            Some("trained") => Kind::Trained,
            Some("speech") => Kind::Speech,
            Some("ocr") => Kind::Ocr,
            _ => Kind::Kagent,
        };
        let record = known.iter().find(|k| k.path == p && shards::now_of(&p) == Some((k.size_bytes, k.modified_ns))).map(|k| (k.sha256.clone(), true));
        match checked_in_root(prev, &p) {
            Ok(m) => b.add(&p, &m, rel, kind, Base::Previous, record),
            Err(why) => b.skip(&p, why),
        }
    }
}

/// A file of KAgent's data folder named by a record with its size and hash.
fn data_file(b: &mut Builder, base: &Path, rel: &Path, to: &Path, size: u64, sha256: &str, kind: Kind) {
    if !plain(rel) {
        return b.skip(&base.join(rel), "its name in the record is not a plain name");
    }
    let from = base.join(rel);
    if std::fs::symlink_metadata(&from).is_err() {
        return; // not installed there
    }
    match checked_in_data(base, &from) {
        Ok(m) if m.len() != size => b.skip(&from, "its size is not the one KAgent recorded: not moved"),
        Ok(m) => b.add(&from, &m, to, kind, Base::Data, Some((sha256.to_string(), false))),
        Err(why) => b.skip(&from, why),
    }
}

/// `<data>/speech/<engine>/<file>` and `<data>/speech/piper/<voice>/<file>` as `installed.json` names them.
fn speech(b: &mut Builder, base: &Path) {
    let Ok(text) = std::fs::read_to_string(base.join("installed.json")) else { return };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return b.skip(&base.join("installed.json"), "it is not valid: the speech files it names are not moved");
    };
    for c in v["choices"].as_array().into_iter().flatten() {
        let (engine, choice) = (c["engine"].as_str().unwrap_or(""), c["choice"].as_str().unwrap_or(""));
        for f in c["files"].as_array().into_iter().flatten() {
            let (Some(name), Some(size), Some(sha)) = (f["name"].as_str(), f["size"].as_u64(), f["sha256"].as_str()) else { continue };
            let rel = if engine == "piper" { Path::new("piper").join(choice).join(name) } else { Path::new(engine).join(name) };
            data_file(b, base, &rel, &Path::new("speech").join(&rel), size, sha, Kind::Speech);
        }
    }
}

/// `<data>/ocr/models/<package>/<file>` and `<data>/ocr/tessdata/<file>` as the pins name them.
fn ocr(b: &mut Builder, base: &Path, pins: &crate::ocr::pins::Pins) {
    let package = Path::new("models").join(crate::ocr::pins::MODEL_NAME);
    for p in &pins.model_files {
        let rel = package.join(&p.name);
        data_file(b, base, &rel, &Path::new("ocr").join(&rel), p.size, &p.sha256, Kind::Ocr);
    }
    for p in &pins.tessdata {
        let rel = Path::new("tessdata").join(&p.name);
        data_file(b, base, &rel, &Path::new("ocr").join(&rel), p.size, &p.sha256, Kind::Ocr);
    }
}
