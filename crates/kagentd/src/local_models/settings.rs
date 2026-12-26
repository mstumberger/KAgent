//! `settings.models` (local-models.md section 9, config.md): where downloaded models are kept.
//! A protected key of the `settings` tool: the owner changes it on the screen only.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use kagent_core::models_folder::refuse::{refused, Places};

use crate::sections::SectionError;
use crate::settings::Settings;

/// The folder when the setting is empty.
pub const DEFAULT_DIR: &str = "~/models";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelsSection {
    /// The folder of downloaded models: absolute or `~/...`; empty means `~/models`.
    pub dir: String,
    /// Minutes a model of the llama.cpp router stays loaded with nothing to do before it sleeps (1 to 240).
    pub idle_minutes: u32,
    /// The router starts with the daemon instead of at the first local request (local-models.md section 13.4).
    pub router_at_start: bool,
}

impl Default for ModelsSection {
    fn default() -> Self {
        Self { dir: String::new(), idle_minutes: 10, router_at_start: false }
    }
}

impl ModelsSection {
    /// What the section must be when it is saved: the shape of every field, and a folder that is not one of the refused values
    /// (`models-folder.md` section 1). The settings file is loaded with `validate_shape` only: a refused value in a file makes the models
    /// folder `unsafe` (nothing is loaded, nothing is downloaded), never the whole settings fail to load.
    pub fn validate(&self) -> Result<(), SectionError> {
        self.validate_shape()?;
        let bad = |message: String| SectionError::Invalid { key: "models".into(), message };
        if self.dir.trim().is_empty() {
            return Ok(());
        }
        let home = std::env::var("HOME").ok();
        match refused(&self.resolve(home.as_deref()), &places(home.as_deref())) {
            Some(why) => Err(bad(format!("dir {why}"))),
            None => Ok(()),
        }
    }

    /// The shape of the fields only (what loading the settings file checks).
    pub fn validate_shape(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: "models".into(), message };
        if !(1..=240).contains(&self.idle_minutes) {
            return Err(bad(format!("idleMinutes is 1 to 240, not {}", self.idle_minutes)));
        }
        let d = self.dir.trim();
        if d.is_empty() {
            return Ok(());
        }
        if d.len() > 4096 || d.contains('\0') || d.contains('\n') {
            return Err(bad("dir is not a folder name".into()));
        }
        if !(d.starts_with('/') || d == "~" || d.starts_with("~/")) {
            return Err(bad(format!("dir must be an absolute folder or start with ~/, not \"{d}\"")));
        }
        if d.split('/').any(|p| p == ".." || p == ".") {
            return Err(bad("dir may not contain .. or .".into()));
        }
        Ok(())
    }

    /// The folder: the setting with `~` read as `home` (a trailing `/` trimmed), else `~/models`.
    pub fn resolve(&self, home: Option<&str>) -> PathBuf {
        let d = self.dir.trim();
        let d = if d.len() > 1 { d.trim_end_matches('/') } else { d };
        expand(if d.is_empty() { DEFAULT_DIR } else { d }, home)
    }

    /// Whether the folder is the default `~/models` (the only one KAgent creates).
    pub fn is_default(&self) -> bool {
        self.dir.trim().is_empty()
    }
}

/// What the setting is compared with: the home folder, the user, KAgent's own folders and its source checkout.
pub fn places(home: Option<&str>) -> Places {
    let p = crate::paths::Paths::resolve();
    let source = Some(PathBuf::from(kagent_core::tools::privinfo::source_dir())).filter(|s| s.is_dir());
    let mut places = Places::of_this_process(home.map(std::path::Path::new), &[p.config, p.data], source);
    places.allow_temp = temp_models_ok();
    places
}

/// The test seam of the UI suites (models-folder.md section 10, fix round M5): a models folder inside a temporary folder passes only
/// in a debug build, only with `KAGENT_TEST_TEMP_MODELS=1`, and only when the daemon's own data folder is itself inside a temporary
/// folder (a suite's throwaway KAGENT_HOME). Asked once per process. A release build, or the owner's daemon, never allows it.
pub fn temp_models_ok() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        let data = crate::paths::Paths::resolve().data;
        let data = std::fs::canonicalize(&data).unwrap_or(data);
        temp_models_allowed(cfg!(debug_assertions), crate::seams::seam("KAGENT_TEST_TEMP_MODELS").as_deref(), &data, &temp_roots())
    })
}

/// The temporary roots, fixed: `/tmp` and `/var/tmp` (canonical). Never the temporary folder of the process, which follows `TMPDIR`, so an
/// environment variable cannot widen the seam to another folder (fix round E).
fn temp_roots() -> Vec<PathBuf> {
    ["/tmp", "/var/tmp"].iter().filter_map(|r| std::fs::canonicalize(r).ok()).collect()
}

/// The rule of `temp_models_ok`, with every input given (so it is tested for a release build too).
pub fn temp_models_allowed(debug: bool, seam: Option<&str>, data: &Path, temp_roots: &[PathBuf]) -> bool {
    debug && seam == Some("1") && temp_roots.iter().any(|r| data != r.as_path() && data.starts_with(r))
}

/// `~` and `~/x` read as the home folder (when there is one).
pub fn expand(path: &str, home: Option<&str>) -> PathBuf {
    match (path.strip_prefix("~/"), path == "~", home) {
        (Some(rest), _, Some(h)) => PathBuf::from(h).join(rest),
        (_, true, Some(h)) => PathBuf::from(h),
        _ => PathBuf::from(path),
    }
}

impl Settings {
    /// The section as the module reads it (the defaults when it is missing or invalid).
    pub fn models_config(&self) -> ModelsSection {
        self.section::<ModelsSection>("models").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_temporary_models_folder_is_allowed_only_in_a_debug_build_with_the_seam_and_a_temporary_data_folder() {
        let roots = [PathBuf::from("/tmp")];
        let data = Path::new("/tmp/kagent-suite-x/data");
        assert!(temp_models_allowed(true, Some("1"), data, &roots));
        assert!(!temp_models_allowed(false, Some("1"), data, &roots), "never in a release build");
        assert!(!temp_models_allowed(true, None, data, &roots), "never without the seam");
        assert!(!temp_models_allowed(true, Some("yes"), data, &roots), "only the value 1");
        assert!(!temp_models_allowed(true, Some("1"), Path::new("/home/someone/.local/share/kagent"), &roots), "never for the owner's data folder");
        assert!(!temp_models_allowed(true, Some("1"), Path::new("/tmp"), &roots), "the temporary folder itself is not a suite's home");
        assert!(!temp_models_allowed(true, Some("1"), Path::new("/tmpx/data"), &roots), "a name that only starts the same is not inside");
        // The daemon under `cargo test` has no seam set: the rule is off.
        assert!(!temp_models_ok());
        // The roots are the two fixed ones, whatever TMPDIR says.
        let fixed: Vec<PathBuf> = ["/tmp", "/var/tmp"].iter().filter_map(|r| std::fs::canonicalize(r).ok()).collect();
        assert_eq!(temp_roots(), fixed);
        // Nothing of the production code reads TMPDIR (through `temp_dir`) to decide it.
        let code = include_str!("settings.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!code.contains(&["std::env::temp", "_dir()"].concat()), "TMPDIR must not widen the seam");
    }

    #[test]
    fn the_default_is_models_in_the_home_folder() {
        let s = ModelsSection::default();
        assert_eq!(s.resolve(Some("/home/a")), PathBuf::from("/home/a/models"));
        assert_eq!(ModelsSection { dir: "/data/m".into(), ..Default::default() }.resolve(Some("/home/a")), PathBuf::from("/data/m"));
        assert_eq!(ModelsSection { dir: "~/ai".into(), ..Default::default() }.resolve(Some("/home/a")), PathBuf::from("/home/a/ai"));
        assert_eq!(expand("~", Some("/home/a")), PathBuf::from("/home/a"));
        assert_eq!(ModelsSection { dir: "/data/m/".into(), ..Default::default() }.resolve(None), PathBuf::from("/data/m"), "a trailing / is trimmed");
    }

    #[test]
    fn a_folder_must_be_absolute_and_plain() {
        for ok in ["", "/data/models", "~/models", "/data/models/"] {
            assert!(ModelsSection { dir: ok.into(), ..Default::default() }.validate().is_ok(), "{ok}");
        }
        for bad in ["models", "../x", "/a/../b", "/a/./b", "~user/x", "/a\0b", "~", "~/", "/", "/tmp/m", "/usr/x", "/run/x"] {
            assert!(ModelsSection { dir: bad.into(), ..Default::default() }.validate().is_err(), "{bad}");
        }
    }

    #[test]
    fn saving_refuses_a_refused_folder_and_loading_does_not() {
        for d in ["/", "/tmp/m", "/usr/x", "~"] {
            let s = ModelsSection { dir: d.into(), ..Default::default() };
            assert!(s.validate().is_err(), "{d}: a save is refused");
            assert!(s.validate_shape().is_ok(), "{d}: a load is not");
        }
        for d in ["models", "/a/../b", "/a\0b"] {
            assert!(ModelsSection { dir: d.into(), ..Default::default() }.validate_shape().is_err(), "{d}: a bad shape fails both");
        }
    }

    #[test]
    fn the_idle_time_is_a_number_of_minutes_in_range() {
        assert_eq!(ModelsSection::default().idle_minutes, 10);
        assert!(ModelsSection { idle_minutes: 0, ..Default::default() }.validate().is_err());
        assert!(ModelsSection { idle_minutes: 241, ..Default::default() }.validate().is_err());
        assert!(ModelsSection { idle_minutes: 240, ..Default::default() }.validate().is_ok());
    }

    #[test]
    fn the_section_is_read_from_the_settings_and_a_typo_fails_loudly() {
        let mut s = Settings::defaults();
        s.extra.insert("models".into(), json!({"dir": "/x/y"}));
        assert_eq!(s.models_config().dir, "/x/y");
        assert!(!s.models_config().router_at_start, "the router starts at the first local request by default");
        s.extra.insert("models".into(), json!({"routerAtStart": true}));
        assert!(s.models_config().router_at_start);
        s.extra.insert("models".into(), json!({"dri": "/x/y"}));
        assert!(s.validate_sections().is_err());
    }
}
