//! `settings.models` (local-models.md section 9, config.md): where downloaded models are kept.
//! A protected key of the `settings` tool: the owner changes it on the screen only.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

/// The folder when the setting is empty.
pub const DEFAULT_DIR: &str = "~/models";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelsSection {
    /// The folder of downloaded models: absolute or `~/...`; empty means `~/models`.
    pub dir: String,
}

impl ModelsSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: "models".into(), message };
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
        if d.split('/').any(|p| p == "..") {
            return Err(bad("dir may not contain ..".into()));
        }
        Ok(())
    }

    /// The folder: the setting with `~` read as `home`, else `~/models`.
    pub fn resolve(&self, home: Option<&str>) -> PathBuf {
        expand(if self.dir.trim().is_empty() { DEFAULT_DIR } else { self.dir.trim() }, home)
    }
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
    fn the_default_is_models_in_the_home_folder() {
        let s = ModelsSection::default();
        assert_eq!(s.resolve(Some("/home/a")), PathBuf::from("/home/a/models"));
        assert_eq!(ModelsSection { dir: "/data/m".into() }.resolve(Some("/home/a")), PathBuf::from("/data/m"));
        assert_eq!(ModelsSection { dir: "~/ai".into() }.resolve(Some("/home/a")), PathBuf::from("/home/a/ai"));
        assert_eq!(expand("~", Some("/home/a")), PathBuf::from("/home/a"));
    }

    #[test]
    fn a_folder_must_be_absolute_and_plain() {
        for ok in ["", "/data/models", "~/models", "~"] {
            assert!(ModelsSection { dir: ok.into() }.validate().is_ok(), "{ok}");
        }
        for bad in ["models", "../x", "/a/../b", "~user/x", "/a\0b"] {
            assert!(ModelsSection { dir: bad.into() }.validate().is_err(), "{bad}");
        }
    }

    #[test]
    fn the_section_is_read_from_the_settings_and_a_typo_fails_loudly() {
        let mut s = Settings::defaults();
        s.extra.insert("models".into(), json!({"dir": "/x/y"}));
        assert_eq!(s.models_config().dir, "/x/y");
        s.extra.insert("models".into(), json!({"dri": "/x/y"}));
        assert!(s.validate_sections().is_err());
    }
}
