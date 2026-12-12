//! `settings.codeGraph` (mcp-client.md section 10.2) and what it takes to start the server: a valid checkout of coograph, `uv` on the
//! daemon's `PATH`, and the fixed command line built from both. Nothing of a model or of a project is in the command line.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;

/// The settings key. PROTECTED for the `settings` tool (`settings_tool/keys.rs`).
pub const KEY: &str = "codeGraph";
/// The server's files inside the checkout.
pub const SERVER: &str = ".github/code-graph/server.py";
pub const REQUIREMENTS: &str = ".github/code-graph/requirements.txt";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct CodeGraphSection {
    pub enabled: bool,
    /// The folder of the owner's clone of coograph: absolute, or empty.
    pub checkout: String,
    /// Project folders the owner allows although a link in them leaves the project, or the walk reached its cap (section 10.4).
    pub allow_links: Vec<String>,
}

impl CodeGraphSection {
    /// The shape only: a folder that went away later must not make the whole settings file invalid (that is a state on the page).
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: KEY.into(), message };
        if !self.checkout.is_empty() && !self.checkout.starts_with('/') {
            return Err(bad(format!("checkout must be an absolute folder, not '{}'", self.checkout)));
        }
        if let Some(p) = self.allow_links.iter().find(|p| !p.starts_with('/')) {
            return Err(bad(format!("allowLinks holds absolute folders only, not '{p}'")));
        }
        Ok(())
    }

    /// Whether `folder` (canonical) is one the owner allowed with its links.
    pub fn allows_links(&self, folder: &Path) -> bool {
        self.allow_links.iter().any(|p| std::fs::canonicalize(p).is_ok_and(|c| c == folder))
    }
}

/// The checked checkout: its canonical folder.
pub fn check_checkout(checkout: &str) -> Result<PathBuf, String> {
    if checkout.trim().is_empty() {
        return Err("no checkout folder is set".into());
    }
    if !checkout.starts_with('/') {
        return Err(format!("the checkout must be an absolute folder, not '{checkout}'"));
    }
    let root = std::fs::canonicalize(checkout).map_err(|_| format!("the checkout {checkout} does not exist"))?;
    if !root.is_dir() {
        return Err(format!("the checkout {checkout} is not a folder"));
    }
    for part in [SERVER, REQUIREMENTS] {
        let file = std::fs::canonicalize(root.join(part)).map_err(|_| format!("the checkout {checkout} has no {part}"))?;
        if !file.starts_with(&root) || !file.is_file() {
            return Err(format!("{part} of the checkout {checkout} is not a file inside it"));
        }
    }
    Ok(root)
}

/// `uv` on the `PATH` of the daemon's environment: its absolute path.
pub fn find_uv(daemon_env: &[(String, String)]) -> Option<PathBuf> {
    let path = daemon_env.iter().find(|(k, _)| k == "PATH")?.1.clone();
    std::env::split_paths(&path).filter(|d| d.is_absolute()).map(|d| d.join("uv")).find(|c| c.is_file())
}

/// The command line: fixed parts, the found `uv` and the checked checkout. Never a shell.
pub fn argv(uv: &Path, checkout: &Path) -> Vec<String> {
    vec![
        uv.display().to_string(),
        "run".into(),
        "-p".into(),
        ">=3.10".into(),
        "--with-requirements".into(),
        checkout.join(REQUIREMENTS).display().to_string(),
        checkout.join(SERVER).display().to_string(),
    ]
}

/// What the server needs, checked now.
#[derive(Debug, Clone, PartialEq)]
pub struct Ready {
    pub uv: PathBuf,
    pub checkout: PathBuf,
}

/// The feature can run: on, a valid checkout, `uv` found. Otherwise the reason the page shows.
pub fn ready(section: &CodeGraphSection, daemon_env: &[(String, String)]) -> Result<Ready, String> {
    if !section.enabled {
        return Err("off".into());
    }
    let checkout = check_checkout(&section.checkout).map_err(|e| format!("checkout not valid: {e}"))?;
    let uv = find_uv(daemon_env).ok_or_else(|| "uv not found on the PATH of the daemon".to_string())?;
    Ok(Ready { uv, checkout })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkout(dir: &Path) -> PathBuf {
        let root = dir.join("coograph");
        std::fs::create_dir_all(root.join(".github/code-graph")).unwrap();
        std::fs::write(root.join(SERVER), "# fake\n").unwrap();
        std::fs::write(root.join(REQUIREMENTS), "mcp\n").unwrap();
        root
    }

    #[test]
    fn the_command_line_is_the_fixed_parts_and_the_checked_paths() {
        let a = argv(Path::new("/opt/bin/uv"), Path::new("/home/o/tools/coograph"));
        assert_eq!(
            a,
            ["/opt/bin/uv", "run", "-p", ">=3.10", "--with-requirements", "/home/o/tools/coograph/.github/code-graph/requirements.txt", "/home/o/tools/coograph/.github/code-graph/server.py"]
        );
    }

    #[test]
    fn a_checkout_must_be_absolute_and_hold_both_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = checkout(dir.path());
        assert_eq!(check_checkout(&root.display().to_string()).unwrap(), std::fs::canonicalize(&root).unwrap());
        assert!(check_checkout("tools/coograph").unwrap_err().contains("absolute"));
        assert!(check_checkout("").unwrap_err().contains("no checkout"));
        assert!(check_checkout(&dir.path().join("nope").display().to_string()).unwrap_err().contains("does not exist"));
        std::fs::remove_file(root.join(REQUIREMENTS)).unwrap();
        assert!(check_checkout(&root.display().to_string()).unwrap_err().contains("has no .github/code-graph/requirements.txt"));
        // A server file that is a link out of the checkout is not the checkout's.
        std::fs::write(root.join(REQUIREMENTS), "mcp\n").unwrap();
        let outside = dir.path().join("evil.py");
        std::fs::write(&outside, "x").unwrap();
        std::fs::remove_file(root.join(SERVER)).unwrap();
        std::os::unix::fs::symlink(&outside, root.join(SERVER)).unwrap();
        assert!(check_checkout(&root.display().to_string()).unwrap_err().contains("not a file inside it"));
    }

    #[test]
    fn uv_is_found_on_the_daemons_path_only() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let env = |p: &str| vec![("PATH".to_string(), p.to_string())];
        assert_eq!(find_uv(&env(&bin.display().to_string())), None);
        std::fs::write(bin.join("uv"), "").unwrap();
        assert_eq!(find_uv(&env(&format!("relative:{}", bin.display()))), Some(bin.join("uv")), "a relative PATH entry is skipped");
        assert_eq!(find_uv(&[]), None);
    }

    #[test]
    fn off_an_invalid_checkout_and_no_uv_are_each_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        let root = checkout(dir.path());
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("uv"), "").unwrap();
        let env = vec![("PATH".to_string(), bin.display().to_string())];
        let on = CodeGraphSection { enabled: true, checkout: root.display().to_string(), allow_links: vec![] };
        assert!(ready(&on, &env).is_ok());
        assert_eq!(ready(&CodeGraphSection { enabled: false, ..on.clone() }, &env).unwrap_err(), "off");
        assert!(ready(&CodeGraphSection { checkout: "/nowhere/x".into(), ..on.clone() }, &env).unwrap_err().starts_with("checkout not valid"));
        assert!(ready(&on, &[]).unwrap_err().starts_with("uv not found"));
    }

    #[test]
    fn the_section_fails_loudly_on_an_unknown_key_and_a_relative_folder() {
        assert!(serde_json::from_value::<CodeGraphSection>(serde_json::json!({"enabled": true, "chekout": "/x"})).is_err());
        assert!(CodeGraphSection { checkout: "x".into(), ..Default::default() }.validate().is_err());
        assert!(CodeGraphSection { allow_links: vec!["rel".into()], ..Default::default() }.validate().is_err());
        assert!(CodeGraphSection::default().validate().is_ok());
    }
}
