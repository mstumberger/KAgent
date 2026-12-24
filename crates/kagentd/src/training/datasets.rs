//! Datasets on disk (training.md section 18.4): the registry `<data>/training/datasets.json`, the checks of a path, the licence (the
//! owner's, a licence file that belongs to the dataset, the card), and the checks again at Start; the import checks again on its own
//! (`dataset_import.rs`). A dataset's files are never written or deleted by KAgent.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::dataset_rows::{each_row, MAX_FILES, MAX_JSON_FILE};
use super::types::RunConfig;
use super::Training;
use crate::local_models::pull::Refusal;

const LICENCES: &str = include_str!("data/licences.json");
/// One writer of the registry at a time.
static WRITE: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LicenceEntry {
    pub id: String,
    pub name: String,
    pub phrases: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LicenceFile {
    schema_version: u32,
    licences: Vec<LicenceEntry>,
}

/// The shipped list of licences, in the order their phrases are tried.
pub fn licences() -> Vec<LicenceEntry> {
    serde_json::from_str::<LicenceFile>(LICENCES).ok().filter(|f| f.schema_version == 1).map(|f| f.licences).unwrap_or_default()
}

/// A data file of a dataset, relative to its root, with its SHA-256 as inspected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DataFile {
    pub rel: String,
    pub sha256: String,
}

/// A dataset of the registry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dataset {
    pub id: String,
    pub name: String,
    /// The canonical path of the file or the folder.
    pub path: String,
    /// The data files, relative to `root()`, each with its SHA-256.
    pub files: Vec<DataFile>,
    pub rows: u32,
    pub sha256: String,
    pub licence: Option<String>,
    /// `owner`, `file:<name>`, `card`, or none.
    pub licence_from: Option<String>,
    /// `disk`, or `hub` for a dataset downloaded from the Hugging Face Hub (datasets.md section 7).
    pub origin: String,
    /// Where a dataset of the Hub came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<HubOrigin>,
    pub added_at: DateTime<Utc>,
}

/// The origin of a dataset downloaded from the Hub: the repository, the commit, the source (`repo` or `parquet`) and its item's key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HubOrigin {
    pub repo: String,
    pub revision: String,
    pub source: String,
    pub key: String,
}

impl Dataset {
    /// The folder the files are relative to: the dataset's folder, or the folder of the one file.
    pub fn root(&self) -> PathBuf {
        let p = Path::new(&self.path);
        if p.is_dir() {
            p.to_path_buf()
        } else {
            p.parent().map(Path::to_path_buf).unwrap_or_default()
        }
    }

    /// Whether this is Hub data (datasets.md section 8): recorded from the Hub, or inside a Hub item's folder (a dataset the owner edited and
    /// added again by hand is still Hub data). Its rows run only in the strict sandbox.
    pub fn is_hub_data(&self) -> bool {
        self.hub.is_some() || self.origin == "hub" || in_hub_item(Path::new(&self.path))
    }
}

/// Whether `path` is inside a folder of a Hub dataset: one of its folders up to 8 levels holds the item's manifest (`kagent-dataset.json`).
pub fn in_hub_item(path: &Path) -> bool {
    path.ancestors().take(8).any(|a| a.join(crate::training::hub::items::MANIFEST).is_file())
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Registry {
    schema_version: u32,
    datasets: Vec<Dataset>,
}

fn data_file(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jsonl") || e.eq_ignore_ascii_case("json"))
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string())
}

fn sha_file(p: &Path) -> std::io::Result<String> {
    let mut h = Sha256::new();
    std::io::copy(&mut std::fs::File::open(p)?, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}

fn too_big(p: &Path) -> Option<String> {
    let big = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) && std::fs::metadata(p).is_ok_and(|m| m.len() > MAX_JSON_FILE);
    big.then(|| format!("{} is above 16 MB: a .json file is read whole, so give it as .jsonl", name_of(p)))
}

/// The data files of a folder, two levels deep, relative to it. A link that leads outside the folder refuses the whole dataset; a link
/// inside it is not followed.
fn files_of(dir: &Path, shown: &str) -> Result<Vec<String>, String> {
    let link_out = || format!("the dataset {shown} holds a link that leads outside it: it is not read");
    let mut out = Vec::new();
    let mut walk = vec![(dir.to_path_buf(), 1)];
    while let Some((at, depth)) = walk.pop() {
        for e in std::fs::read_dir(&at).map_err(|e| format!("the dataset {shown} cannot be read ({e})"))?.flatten() {
            let p = e.path();
            let meta = std::fs::symlink_metadata(&p).map_err(|_| link_out())?;
            if meta.file_type().is_symlink() {
                match std::fs::canonicalize(&p) {
                    Ok(real) if real.starts_with(dir) => continue,
                    _ => return Err(link_out()),
                }
            }
            if meta.is_dir() && depth < 2 {
                walk.push((p, depth + 1));
            } else if meta.is_file() && data_file(&p) {
                if let Some(why) = too_big(&p) {
                    return Err(why);
                }
                out.push(p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().to_string());
                if out.len() > MAX_FILES {
                    return Err(format!("the dataset {shown} holds more than {MAX_FILES} data files: join them into fewer .jsonl files"));
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

fn normal(text: &str) -> String {
    text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `name` is a licence file of the dataset at `canonical` (training.md section 18.4): for a folder, `LICENSE`, `LICENCE` or `COPYING`,
/// bare or `.md` or `.txt`; for a file `<file>`, `<file>.LICENSE` or `<file>.LICENCE` beside it. Any case.
fn licence_name(name: &str, single: Option<&str>) -> bool {
    let up = name.to_uppercase();
    match single {
        Some(file) => [".LICENSE", ".LICENCE"].iter().any(|s| up == format!("{}{s}", file.to_uppercase())),
        None => ["LICENSE", "LICENCE", "COPYING"].iter().any(|b| up == *b || up == format!("{b}.MD") || up == format!("{b}.TXT")),
    }
}

/// The licence of the dataset at `canonical` (a folder or one file), read from its files as they are now: a licence file of its own whose
/// text holds a known phrase (two files naming two licences answer nothing), else, for a folder, the `license:` of its card's front matter.
pub fn licence_now(canonical: &Path) -> Option<(String, String)> {
    found_licence(canonical, &licences())
}

fn found_licence(canonical: &Path, known: &[LicenceEntry]) -> Option<(String, String)> {
    let single = (!canonical.is_dir()).then(|| name_of(canonical));
    let dir = if single.is_some() { canonical.parent()? } else { canonical };
    let mut names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    let (mut found, mut two): (Option<(String, String)>, bool) = (None, false);
    for name in names.iter().filter(|n| licence_name(n, single.as_deref())) {
        let Ok(file) = std::fs::File::open(dir.join(name)) else { continue };
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut std::io::Read::take(file, 65_536), &mut text);
        let text = normal(&text);
        if let Some(l) = known.iter().find(|l| l.phrases.iter().any(|p| text.contains(&normal(p)))) {
            match &found {
                Some((other, _)) if *other != l.id => two = true,
                Some(_) => {}
                None => found = Some((l.id.clone(), format!("file:{name}"))),
            }
        }
    }
    // Two files naming two licences answer nothing: the card decides, for a folder.
    let found = found.filter(|_| !two);
    if found.is_some() || single.is_some() {
        return found;
    }
    let readme = dir.join("README.md");
    if !std::fs::symlink_metadata(&readme).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let mut card = String::new();
    std::io::Read::read_to_string(&mut std::io::Read::take(std::fs::File::open(&readme).ok()?, 65_536), &mut card).ok()?;
    let body = card.strip_prefix("---\n")?;
    let front = &body[..body.find("\n---")?];
    let value = front.lines().find_map(|l| l.strip_prefix("license:"))?.trim().trim_matches(|c| c == '"' || c == '\'');
    known.iter().find(|l| l.id.eq_ignore_ascii_case(value)).map(|l| (l.id.clone(), "card".into()))
}

/// The checks of a path, the licence and the rows: the dataset as the registry keeps it, or the refusal.
pub fn inspect(path: &str, owner_licence: Option<&str>) -> Result<Dataset, String> {
    let raw = Path::new(path);
    if !raw.is_absolute() {
        return Err(format!("the dataset {path} is not an absolute path"));
    }
    let protected = || format!("the dataset {path} is a protected place (KAgent's own data, credentials, keys): it is never a source");
    if super::code_source::protected(raw) {
        return Err(protected());
    }
    let canonical = std::fs::canonicalize(raw).map_err(|_| format!("the dataset {path} does not exist"))?;
    if super::code_source::protected(&canonical) {
        return Err(protected());
    }
    let name = name_of(&canonical);
    let files = if canonical.is_dir() {
        let f = files_of(&canonical, path)?;
        if f.is_empty() {
            return Err(format!("no .jsonl or .json file is in {name}"));
        }
        f
    } else {
        if !data_file(&canonical) {
            return Err(format!("only .jsonl and .json files are read (one JSON object per line, or an array of objects); {name} is not one"));
        }
        if let Some(why) = too_big(&canonical) {
            return Err(why);
        }
        vec![name.clone()]
    };
    let root = if canonical.is_dir() { canonical.clone() } else { canonical.parent().map(Path::to_path_buf).unwrap_or_default() };
    let (mut rows, mut sums, mut data) = (0u32, String::new(), Vec::new());
    for f in files {
        let p = root.join(&f);
        each_row(&p, |r| {
            rows += u32::from(r.is_ok());
            true
        })
        .map_err(|e| format!("the dataset {path} cannot be read ({e})"))?;
        let sha256 = sha_file(&p).map_err(|e| format!("the dataset {path} cannot be read ({e})"))?;
        sums.push_str(&format!("{f} {sha256}\n"));
        data.push(DataFile { rel: f, sha256 });
    }
    if rows == 0 {
        return Err(format!("no row of {name} has an instruction and a solution (fields read: instruction, prompt, question, problem; solution, output, response, completion, answer, code)"));
    }
    let sha256 = format!("{:x}", Sha256::digest(sums.as_bytes()));
    let known = licences();
    let (licence, licence_from) = match owner_licence.map(str::trim).filter(|l| !l.is_empty()) {
        Some(x) => {
            let l = known.iter().find(|l| l.id.eq_ignore_ascii_case(x)).ok_or_else(|| format!("\"{x}\" is not a licence KAgent knows (an SPDX id of the list, for example MIT or Apache-2.0)"))?;
            (Some(l.id.clone()), Some("owner".to_string()))
        }
        None => found_licence(&canonical, &known).map_or((None, None), |(l, from)| (Some(l), Some(from))),
    };
    // The id is of the place and the content: a changed dataset added again is a new record.
    let id = format!("ds-{}", &format!("{:x}", Sha256::digest(format!("{}\n{sha256}", canonical.to_string_lossy()).as_bytes()))[..8]);
    Ok(Dataset { id, name, path: canonical.display().to_string(), files: data, rows, sha256, licence, licence_from, origin: "disk".into(), hub: None, added_at: Utc::now() })
}

impl Training {
    fn registry_file(&self) -> PathBuf {
        self.store.root.join("datasets.json")
    }

    fn registry(&self) -> Registry {
        std::fs::read_to_string(self.registry_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn save_registry(&self, mut r: Registry) -> Result<(), Refusal> {
        r.schema_version = 1;
        super::store::write_atomic(&self.registry_file(), &serde_json::to_string_pretty(&r).unwrap_or_default()).map_err(|e| Refusal::Upstream(format!("the list of datasets could not be saved ({e})")))
    }

    /// The registry's datasets, in the order they were added.
    pub fn datasets_list(&self) -> Vec<Dataset> {
        self.registry().datasets
    }

    /// `POST /api/training/datasets`: add (or read again) the dataset at `path`.
    pub fn add_dataset(&self, path: &str, licence: Option<&str>) -> Result<Dataset, Refusal> {
        let d = inspect(path, licence).map_err(Refusal::Invalid)?;
        self.record(d)
    }

    /// The rows folder of a dataset downloaded from the Hub (datasets.md section 7): every check of `inspect`, as for a dataset on disk, then
    /// recorded with `origin: "hub"`.
    pub fn add_hub_dataset(&self, path: &str, licence: Option<&str>, origin: HubOrigin) -> Result<Dataset, Refusal> {
        let mut d = inspect(path, licence).map_err(Refusal::Invalid)?;
        d.origin = "hub".into();
        d.hub = Some(origin);
        self.record(d)
    }

    fn record(&self, d: Dataset) -> Result<Dataset, Refusal> {
        let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
        let mut r = self.registry();
        // Adding a path again replaces the record of that path (its id changes with its content).
        r.datasets.retain(|x| x.id != d.id && x.path != d.path);
        r.datasets.push(d.clone());
        self.save_registry(r)?;
        Ok(d)
    }

    /// `DELETE /api/training/datasets/<id>`: the entry only; the files stay.
    pub fn remove_dataset(&self, id: &str) -> Result<(), Refusal> {
        let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
        let mut r = self.registry();
        let before = r.datasets.len();
        r.datasets.retain(|x| x.id != id);
        if r.datasets.len() == before {
            return Err(Refusal::Missing(format!("no dataset {id}")));
        }
        self.save_registry(r)
    }

    /// The cheap check of Start, before the run is made: each dataset of the run is in the registry.
    pub(crate) fn datasets_known(&self, config: &RunConfig) -> Result<(), Refusal> {
        let registry = self.registry();
        match config.datasets.iter().find(|rd| !registry.datasets.iter().any(|d| d.id == rd.id)) {
            Some(rd) => Err(Refusal::Invalid(format!("no dataset {}: add it first", rd.id))),
            None => Ok(()),
        }
    }

    /// The checks of Start for each dataset of the run: in the registry, unchanged, and with a known licence unless the owner allows
    /// datasets without one. The lines of `sources.json`: the run's own record of each dataset, which the import reads (never the registry).
    pub(crate) fn prepare_datasets(&self, config: &RunConfig) -> Result<Vec<Value>, Refusal> {
        let allow = self.settings.read().unwrap().training_config().allow_unknown_licence;
        let registry = self.registry();
        let mut out = Vec::new();
        for rd in &config.datasets {
            let d = registry.datasets.iter().find(|d| d.id == rd.id).ok_or_else(|| Refusal::Invalid(format!("no dataset {}: add it first", rd.id)))?;
            let owner = d.licence.as_deref().filter(|_| d.licence_from.as_deref() == Some("owner"));
            let now = inspect(&d.path, owner).map_err(Refusal::Invalid)?;
            if now.sha256 != d.sha256 || now.id != d.id {
                return Err(Refusal::Invalid(format!("the dataset {} changed since it was added (its SHA-256 differs): add it again so its licence and rows are read anew", d.name)));
            }
            if now.licence.is_none() && !allow {
                return Err(Refusal::Invalid(format!("the dataset {} has no known licence: KAgent does not use it unless you allow datasets without a known licence (Settings, Training)", d.name)));
            }
            out.push(json!({"id": d.id, "name": d.name, "path": d.path, "files": now.files, "sha256": now.sha256, "rows": now.rows, "licence": now.licence, "licenceFrom": now.licence_from, "hub": d.is_hub_data()}));
        }
        Ok(out)
    }
}
