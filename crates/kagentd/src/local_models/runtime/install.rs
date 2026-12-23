//! Placing a build (local-models.md sections 13F.1 and 13F.7): the folder `<data>/llama/`, the record `installed.json`, and the steps
//! from the downloaded archives to a proven build: the digest again, the guarded unpack, the trust walk, the proof, one rename, the
//! record. A build that fails a check before the proof is never run. The folder of a build is never read from the record: it is built
//! again from the checked tag and backend.

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::release::{self, Asset, Part};
use super::archive::Archive;
use super::{prove, unpack, Backend};
use crate::local_models::router_binary::{chain, check, fs_meta, Binary, Owner};

/// `<data>/llama/` and what is in it.
#[derive(Debug, Clone)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    pub fn new(data: &Path) -> Self {
        Self { root: data.join("llama") }
    }

    pub fn builds(&self) -> PathBuf {
        self.root.join("builds")
    }

    pub fn staging(&self) -> PathBuf {
        self.root.join("staging")
    }

    pub fn installed_file(&self) -> PathBuf {
        self.root.join("installed.json")
    }

    /// `builds/<tag>-<backend>`, only for a valid tag.
    pub fn build_dir(&self, tag: &str, backend: Backend) -> Option<PathBuf> {
        release::valid_tag(tag).then(|| self.builds().join(format!("{tag}-{}", backend.id())))
    }

    /// `staging/<tag>-<backend>.unpacking`.
    fn unpacking(&self, tag: &str, backend: Backend) -> PathBuf {
        self.staging().join(format!("{tag}-{}.unpacking", backend.id()))
    }

    /// The folders, made when missing: the root and `staging/` private (0700), `builds/` 0755. The data folder above is the daemon's.
    pub fn ensure(&self) -> std::io::Result<()> {
        if let Some(data) = self.root.parent() {
            std::fs::create_dir_all(data)?;
        }
        for (dir, mode) in [(&self.root, 0o700), (&self.staging(), 0o700), (&self.builds(), 0o755)] {
            match std::fs::symlink_metadata(dir) {
                Ok(m) if m.is_dir() => {}
                Ok(_) => return Err(std::io::Error::other(format!("{} is not a folder", dir.display()))),
                Err(_) => std::fs::DirBuilder::new().mode(mode).create(dir)?,
            }
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode))?;
        }
        Ok(())
    }
}

/// One placed build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Build {
    pub tag: String,
    pub backend: Backend,
    pub sha256s: Vec<String>,
    pub installed_at: String,
}

/// `installed.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Installed {
    pub active: Build,
    pub previous: Option<Build>,
}

/// The record, `Ok(None)` when there is none; a file that is not one (damaged, an unknown field, a bad tag) is an error in words.
pub fn read_installed(layout: &Layout) -> Result<Option<Installed>, String> {
    let file = layout.installed_file();
    let text = match std::fs::symlink_metadata(&file) {
        Err(_) => return Ok(None),
        Ok(m) if !m.is_file() || m.len() > 64 * 1024 => return Err(format!("{} is not KAgent's record of a build: it was not read", file.display())),
        Ok(_) => std::fs::read_to_string(&file).map_err(|e| format!("{} could not be read ({e})", file.display()))?,
    };
    let i: Installed = serde_json::from_str(&text).map_err(|_| format!("{} is damaged: it was not read", file.display()))?;
    if std::iter::once(&i.active).chain(i.previous.as_ref()).any(|b| !release::valid_tag(&b.tag)) {
        return Err(format!("{} names a build that is not a llama.cpp tag: it was not read", file.display()));
    }
    Ok(Some(i))
}

/// Written atomically: a fresh 0600 file, then a rename.
pub fn write_installed(layout: &Layout, i: &Installed) -> std::io::Result<()> {
    let tmp = layout.root.join("installed.json.tmp");
    unpack::remove_any(&tmp);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    std::io::Write::write_all(&mut f, serde_json::to_string_pretty(i).unwrap_or_default().as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&tmp, layout.installed_file())
}

/// Who may own what is run, and where a test's trust walk stops (section 13.1).
pub struct Trust<'a> {
    pub owner: &'a Owner,
    pub stop: Option<&'a Path>,
}

/// The `llama-server` of a build folder, checked as section 13F.2 says. The folder is resolved to its real path first (a link in `<data>`
/// or above it must not hide the real parents, which are then walked), the binary must be the plain file `<real folder>/llama-server`,
/// the trust walk runs over it and every REAL folder above it, and the tree rule of the guarded unpack holds, with every entry owned by
/// the owner (entries are looked at without following links).
pub fn check_build(dir: &Path, trust: &Trust) -> Binary {
    let bin = dir.join("llama-server");
    let refuse = |why: String| Binary::Refused { path: bin.clone(), why: format!("KAgent's llama.cpp build {} is not used: {why}", dir.display()) };
    // The folder itself is never a link (a link in `<data>` or above it is walked through its real parents; this one is KAgent's own folder).
    if std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return refuse("its folder is a link".into());
    }
    match std::fs::symlink_metadata(&bin) {
        Ok(m) if m.file_type().is_file() => {}
        Ok(_) => return refuse("its llama-server is not a plain file".into()),
        Err(_) => return refuse("its llama-server is gone; set llama.cpp up again".into()),
    }
    let (real_dir, real_bin) = match (std::fs::canonicalize(dir), std::fs::canonicalize(&bin)) {
        (Ok(d), Ok(b)) => (d, b),
        (Err(e), _) | (_, Err(e)) => return refuse(format!("it cannot be resolved ({e})")),
    };
    if real_bin != real_dir.join("llama-server") {
        return refuse("its llama-server is not in its folder".into());
    }
    if let Err(why) = check(&chain(&real_dir, &real_bin, trust.stop), trust.owner, fs_meta) {
        return refuse(why);
    }
    match unpack::read_tree(&real_dir, trust.owner.uid) {
        Ok(_) => Binary::Found(real_bin),
        Err(why) => refuse(why),
    }
}

/// What a setup downloaded into `staging/`: the build and its archives with the size and SHA-256 each must have.
#[derive(Debug, Clone)]
pub struct Staged {
    pub tag: String,
    pub backend: Backend,
    pub assets: Vec<Asset>,
}

/// Whether a failure leaves the verified archives in `staging/` (a failed proof: a retry after a reboot needs no new download).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub why: String,
    pub archives_kept: bool,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// What a test may stand in for (never set in the daemon): a step run between the digest and the unpack, the disk's free space, and a
/// failure between the two renames of `place`.
#[derive(Default)]
pub struct Seams<'a> {
    pub after_digest: Option<&'a (dyn Fn() + Sync)>,
    pub free_mb: Option<u64>,
    pub fail_between_renames: bool,
}

/// Steps 1 to 6 of section 13F.7. The unpacking folder is removed on every failure.
pub async fn install(layout: &Layout, staged: &Staged, trust: &Trust<'_>) -> Result<Build, Failed> {
    install_with(layout, staged, trust, &Seams::default()).await
}

pub async fn install_with(layout: &Layout, staged: &Staged, trust: &Trust<'_>, seams: &Seams<'_>) -> Result<Build, Failed> {
    let fail = |why: String| Failed { why, archives_kept: false };
    let n = release::tag_number(&staged.tag).ok_or_else(|| fail("that is not a build of llama.cpp".into()))?;
    let parts = release::parts(staged.backend);
    let names: Vec<String> = parts.iter().filter_map(|p| release::asset_name(&staged.tag, staged.backend, *p)).collect();
    if names.len() != parts.len() || staged.assets.iter().map(|a| &a.name).ne(names.iter()) {
        return Err(fail("the downloaded files are not the archives of this build".into()));
    }
    layout.ensure().map_err(|e| fail(format!("{} could not be made ({e})", layout.root.display())))?;
    let archives: Vec<PathBuf> = names.iter().map(|n| layout.staging().join(n)).collect();
    let remove_archives = || archives.iter().for_each(|a| unpack::remove_any(a));
    // 1. Each archive is opened ONCE and its digest is computed from the open file; the unpack reads that same file, never the path.
    let mut open = Vec::new();
    for (path, asset) in archives.iter().zip(&staged.assets) {
        let p = path.clone();
        let opened = tokio::task::spawn_blocking(move || Archive::open(&p)).await.ok().and_then(Result::ok);
        match opened {
            Some(a) if a.sha256 == asset.sha256 => open.push(a),
            _ => {
                remove_archives();
                return Err(fail(format!("{} did not match its published SHA-256 and was deleted", asset.name)));
            }
        }
    }
    if let Some(f) = seams.after_digest {
        f();
    }
    // 2. The guarded unpack, the main archive first, the runtime into the same folder.
    let dir = layout.unpacking(&staged.tag, staged.backend);
    let tops: Vec<(Archive, String)> = open.into_iter().zip(parts).filter_map(|(a, p)| release::top_folder(&staged.tag, staged.backend, *p).map(|t| (a, t))).collect();
    if let Err(why) = unpack::unpack(&tops, &dir, seams.free_mb).await {
        // Too little room is no fault of the archives: they stay for a retry once there is room.
        let no_room = why.starts_with(unpack::NO_ROOM);
        if !no_room {
            remove_archives();
        }
        return Err(Failed { why, archives_kept: no_room });
    }
    let placed = async {
        // 3. A plain file, trusted. Nothing that failed so far was run.
        let bin = match check_build(&dir, trust) {
            Binary::Found(b) => b,
            Binary::Refused { why, .. } => return Err(fail(why)),
            Binary::Missing => return Err(fail("the archive has no llama-server".into())),
        };
        // 4 and 5. The proof.
        prove::prove(&bin, n, staged.backend).await.map_err(|why| Failed { why, archives_kept: true })?;
        // 6. The swap by rename, the record, the archives gone.
        place(layout, staged, &dir, seams).map_err(fail)
    };
    let done = placed.await;
    match &done {
        Err(f) if !f.archives_kept => {
            unpack::remove_any(&dir);
            remove_archives();
        }
        Err(_) => unpack::remove_any(&dir),
        Ok(_) => remove_archives(),
    }
    done
}

/// `builds/<tag>-<backend>.old`: where the build that is being replaced waits until the new one is in place (rollback by rename).
fn aside(target: &Path) -> PathBuf {
    let mut name = target.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".old");
    target.with_file_name(name)
}

/// The folder becomes `builds/<tag>-<backend>`, the record names it active and the former active previous; a build that drops out is
/// removed. The build in place is never removed before the new one is: it is renamed aside, the new folder is renamed in, and any
/// failure renames the old one back. A crash between the two renames leaves `<name>.old` and no `<name>`; `recover` puts it back.
/// Possible states on disk: (1) only `<name>`: the old build, or the new one after the swap; (2) `<name>.old` and no `<name>`: crash
/// between the renames, `recover` restores the old one; (3) both: the new build is in place, `recover` removes `.old`.
fn place(layout: &Layout, staged: &Staged, dir: &Path, seams: &Seams) -> Result<Build, String> {
    let target = layout.build_dir(&staged.tag, staged.backend).ok_or("that is not a build of llama.cpp")?;
    let old = read_installed(layout).ok().flatten();
    let kept = aside(&target);
    unpack::remove_any(&kept);
    let had = std::fs::symlink_metadata(&target).is_ok();
    if had {
        std::fs::rename(&target, &kept).map_err(|e| format!("the build in place could not be set aside ({e})"))?;
    }
    let undo = |why: String| {
        unpack::remove_any(&target);
        if had {
            let _ = std::fs::rename(&kept, &target);
        }
        why
    };
    if seams.fail_between_renames {
        return Err(undo("a failure between the two renames (test)".into()));
    }
    std::fs::rename(dir, &target).map_err(|e| undo(format!("the build could not be put in place ({e})")))?;
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).map_err(|e| undo(e.to_string()))?;
    let build = Build { tag: staged.tag.clone(), backend: staged.backend, sha256s: staged.assets.iter().map(|a| a.sha256.clone()).collect(), installed_at: now() };
    let same = |b: &Build| b.tag == build.tag && b.backend == build.backend;
    let (previous, dropped) = match old {
        Some(o) if same(&o.active) => (o.previous, None),
        Some(o) => (Some(o.active), o.previous),
        None => (None, None),
    };
    write_installed(layout, &Installed { active: build.clone(), previous: previous.clone() }).map_err(|e| undo(format!("the record of the build could not be written ({e})")))?;
    unpack::remove_any(&kept);
    if let Some(d) = dropped.filter(|d| !same(d) && previous.as_ref() != Some(d)) {
        if let Some(p) = layout.build_dir(&d.tag, d.backend) {
            unpack::remove_any(&p);
        }
    }
    Ok(build)
}

/// At start-up, before anything looks for a build: a crash between the renames of `place` leaves `builds/<name>.old` (state 2: the old
/// build is renamed back, or state 3: the new one is in place, the old one is removed), and a crash while unpacking leaves
/// `staging/*.unpacking` (removed; the verified archives next to it stay for a retry). Nothing else is touched; never follows a link.
pub fn recover(layout: &Layout) {
    if let Ok(rd) = std::fs::read_dir(layout.builds()) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(base) = name.strip_suffix(".old") else { continue };
            // A link is never put back (and never followed): only a folder KAgent set aside.
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let target = layout.builds().join(base);
            if std::fs::symlink_metadata(&target).is_ok() {
                unpack::remove_any(&e.path());
            } else {
                let _ = std::fs::rename(e.path(), target);
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(layout.staging()) {
        for e in rd.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".unpacking")) {
            unpack::remove_any(&e.path());
        }
    }
}

/// The archives of a setup of `tag` for `backend` that `staging/` holds, by part; `None` while one is still missing.
pub fn staged_files(layout: &Layout, tag: &str, backend: Backend) -> Option<Vec<(Part, PathBuf)>> {
    release::parts(backend)
        .iter()
        .map(|p| {
            let path = layout.staging().join(release::asset_name(tag, backend, *p)?);
            std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()).then_some((*p, path))
        })
        .collect()
}
