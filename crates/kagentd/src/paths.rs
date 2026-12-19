//! KAgent paths: `~/.config/kagent/` + `~/.local/share/kagent/`, with `KAGENT_HOME`
//! overriding both (tests use `KAGENT_HOME=$(mktemp -d)`).

use std::path::PathBuf;

use kagent_core::skills::{SkillRoot, SkillSource};

#[derive(Clone, Debug)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
}

/// The port of the API: 7878, or `KAGENT_PORT` for an instance under `KAGENT_HOME` (the footprint test starts one on a
/// spare port). Without `KAGENT_HOME` the variable is ignored: the owner's daemon always answers on 7878.
pub fn port() -> u16 {
    if std::env::var_os("KAGENT_HOME").is_some() {
        if let Some(p) = std::env::var("KAGENT_PORT").ok().and_then(|p| p.parse::<u16>().ok()).filter(|p| *p >= 1024) {
            return p;
        }
    }
    7878
}

impl Paths {
    pub fn resolve() -> Self {
        if let Ok(home) = std::env::var("KAGENT_HOME") {
            let home = PathBuf::from(home);
            return Self { config: home.join("config"), data: home.join("data") };
        }
        // A unit test never reads or writes the owner's folders (108 tests reach this through `Dirs::resolve` and the API helpers):
        // without KAGENT_HOME the test binary gets a folder of its own process under the temporary folder, which nothing creates
        // unless a test writes there.
        #[cfg(test)]
        return Self::unit_test_home();
        #[allow(unreachable_code)]
        let config = dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("kagent");
        let data = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("kagent");
        Self { config, data }
    }

    /// The folders of a unit test binary run without `KAGENT_HOME`: never `~/.config/kagent` or `~/.local/share/kagent`.
    #[cfg(test)]
    pub fn unit_test_home() -> Self {
        let home = std::env::temp_dir().join(format!("kagent-unit-{}", std::process::id()));
        Self { config: home.join("config"), data: home.join("data") }
    }

    pub fn settings(&self) -> PathBuf {
        self.config.join("settings.json")
    }
    pub fn providers(&self) -> PathBuf {
        self.config.join("providers.json")
    }
    pub fn token(&self) -> PathBuf {
        self.config.join("token")
    }
    pub fn sessions(&self) -> PathBuf {
        self.data.join("sessions")
    }
    /// Skill roots, lowest precedence first (skills.md section 2): the bundled
    /// playbooks, the imported skills and the owner's own.
    pub fn skills_roots(&self) -> Vec<SkillRoot> {
        vec![
            SkillRoot { source: SkillSource::Bundled, path: bundled_skills() },
            SkillRoot { source: SkillSource::Imported, path: self.config.join("skills-imported") },
            SkillRoot { source: SkillSource::User, path: self.config.join("skills") },
        ]
    }
    /// `<data>/skill-usage.json`: how often each skill was loaded.
    pub fn skill_usage(&self) -> PathBuf {
        self.data.join("skill-usage.json")
    }
    pub fn web_dist(&self) -> PathBuf {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
        web_dist_of(&exe)
    }
}

/// The web files of the binary `exe`. An installed release (`<release>/bin/kagentd` with its marker, install.md section 2) has only
/// one place: `<release>/web/dist`; no other folder counts for it, not even when that place is missing. Otherwise the repo's when run
/// from `target/<profile>/` (two levels up), then the working directory's `web/dist`.
pub fn web_dist_of(exe: &std::path::Path) -> PathBuf {
    if let Some(release) = installed_release(exe) {
        return release.join("web/dist");
    }
    let candidates = [exe.parent().map(|p| p.join("../../web/dist")).map(canonical_opt).unwrap_or(None), canonical_opt(PathBuf::from("web/dist"))];
    candidates.into_iter().flatten().next().unwrap_or_else(|| PathBuf::from("web/dist"))
}

/// The release folder of `exe` when this is an installed release: `<release>/bin/<exe>` with the marker file that `scripts/install.sh`
/// writes (`<release>/.kagent-release`), and neither the release folder, its `bin` folder nor the marker writable by group or others.
/// A `../` place without the marker does not count: a folder somebody else can write is not where the web files and skills come from.
pub fn installed_release(exe: &std::path::Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let bin = exe.parent()?;
    let release = bin.parent()?;
    let tight = |p: &std::path::Path| std::fs::metadata(p).map(|m| m.permissions().mode() & 0o022 == 0).unwrap_or(false);
    let marker = release.join(".kagent-release");
    (marker.is_file() && tight(&marker) && tight(release) && tight(bin)).then(|| release.to_path_buf())
}

/// The bundled skills of the running binary (`bundled_skills_of`).
fn bundled_skills() -> PathBuf {
    bundled_skills_of(&std::env::current_exe().unwrap_or_else(|_| PathBuf::from(".")))
}

/// The bundled skills of `exe`. An installed release has only `<release>/skills` (no other folder counts for it). Otherwise repo
/// `skills/` in dev (next to the binary, or the working directory), then `/usr/share/kagent/skills`: the first that exists.
pub fn bundled_skills_of(exe: &std::path::Path) -> PathBuf {
    if let Some(release) = installed_release(exe) {
        return release.join("skills");
    }
    [
        exe.parent().map(|p| p.join("../../skills")).map(canonical_opt).unwrap_or(None),
        canonical_opt(PathBuf::from("skills")),
        canonical_opt(PathBuf::from("/usr/share/kagent/skills")),
    ]
    .into_iter()
    .flatten()
    .next()
    .unwrap_or_else(|| PathBuf::from("skills"))
}

fn canonical_opt(p: PathBuf) -> Option<PathBuf> {
    std::fs::canonicalize(&p).ok().filter(|c| c.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_roots_are_bundled_imported_and_user_and_usage_is_in_data() {
        let paths = Paths { config: PathBuf::from("/tmp/kagent-paths-test/config"), data: PathBuf::from("/tmp/kagent-paths-test/data") };
        let roots = paths.skills_roots();
        let sources: Vec<SkillSource> = roots.iter().map(|r| r.source).collect();
        assert_eq!(sources, [SkillSource::Bundled, SkillSource::Imported, SkillSource::User], "lowest precedence first");
        assert_eq!(roots[1].path, PathBuf::from("/tmp/kagent-paths-test/config/skills-imported"));
        assert_eq!(roots[2].path, PathBuf::from("/tmp/kagent-paths-test/config/skills"));
        assert_eq!(paths.skill_usage(), PathBuf::from("/tmp/kagent-paths-test/data/skill-usage.json"));
    }

    #[test]
    fn a_unit_test_never_resolves_the_owners_folders() {
        if std::env::var_os("KAGENT_HOME").is_some() {
            return; // the run chose a home of its own
        }
        let p = Paths::resolve();
        let owner = [dirs::config_dir().map(|d| d.join("kagent")), dirs::data_dir().map(|d| d.join("kagent"))];
        for d in [&p.config, &p.data] {
            assert!(d.starts_with(std::env::temp_dir()), "{}", d.display());
            assert!(owner.iter().flatten().all(|o| !d.starts_with(o)), "{}", d.display());
        }
    }

    /// A release folder as `scripts/install.sh` makes it: `bin/`, `web/dist/`, `skills/` and the marker.
    fn release(marker: bool) -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let rel = d.path().join("releases/abc");
        for sub in ["bin", "web/dist", "skills"] {
            std::fs::create_dir_all(rel.join(sub)).unwrap();
        }
        if marker {
            std::fs::write(rel.join(".kagent-release"), "kagent-release 1\n").unwrap();
        }
        // As the installer leaves them: not writable by group or others, whatever this process's umask is.
        use std::os::unix::fs::PermissionsExt;
        for p in [rel.clone(), rel.join("bin"), rel.join(".kagent-release")] {
            if p.exists() {
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(if p.is_dir() { 0o755 } else { 0o644 })).unwrap(); // not a program: the mode of release folders
            }
        }
        (d, rel)
    }

    #[test]
    fn an_installed_release_finds_its_web_files_next_to_its_bin_folder() {
        let (_d, rel) = release(true);
        assert_eq!(web_dist_of(&rel.join("bin/kagentd")), rel.join("web/dist"));
        assert_eq!(installed_release(&rel.join("bin/kagentd")), Some(rel));
    }

    /// With an installed release only the places with the marker count: a `web/dist` and a `skills` two levels above `bin/` (here
    /// `<root>/releases/web/dist` and `<root>/releases/skills`, folders without the marker) are never used for it.
    #[test]
    fn an_installed_release_uses_only_its_own_places() {
        let (d, rel) = release(true);
        std::fs::create_dir_all(d.path().join("releases/web/dist")).unwrap();
        std::fs::create_dir_all(d.path().join("releases/skills")).unwrap();
        let exe = rel.join("bin/kagentd");
        assert_eq!(exe.parent().unwrap().join("../../web/dist").canonicalize().unwrap(), d.path().join("releases/web/dist").canonicalize().unwrap(), "the old first place exists");
        assert_eq!(web_dist_of(&exe), rel.join("web/dist"));
        assert_eq!(bundled_skills_of(&exe), rel.join("skills"));
        std::fs::remove_dir_all(rel.join("web/dist")).unwrap();
        assert_eq!(web_dist_of(&exe), rel.join("web/dist"), "a missing place of the release is not replaced by another folder");
    }

    #[test]
    fn a_folder_without_the_marker_or_writable_by_others_is_no_release() {
        let (_d, rel) = release(false);
        assert_eq!(installed_release(&rel.join("bin/kagentd")), None, "no marker");
        assert_eq!(web_dist_of(&rel.join("bin/kagentd")), PathBuf::from("web/dist"), "and so no web files from there");
        let (_d2, rel2) = release(true);
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&rel2, std::fs::Permissions::from_mode(0o775)).unwrap(); // not a program
        assert_eq!(installed_release(&rel2.join("bin/kagentd")), None, "a release folder the group can write");
        std::fs::set_permissions(&rel2, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
        std::fs::set_permissions(rel2.join("bin"), std::fs::Permissions::from_mode(0o757)).unwrap(); // not a program
        assert_eq!(installed_release(&rel2.join("bin/kagentd")), None, "a bin folder others can write");
    }
}
