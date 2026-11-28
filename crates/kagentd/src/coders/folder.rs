//! Which folder a coder run may work in (coders.md section 3): one of the owner's projects, or a folder he approved in the card
//! of the call; never `/`, the home folder itself, or KAgent's own `<config>` and `<data>` (or a folder that holds them).

use std::path::{Path, PathBuf};

/// The canonical folder for `path`, or why not.
pub fn check(path: &Path, home: &Path, own: &[PathBuf]) -> Result<PathBuf, String> {
    let canonical = std::fs::canonicalize(path).map_err(|_| format!("{} is not a folder", path.display()))?;
    if !canonical.is_dir() {
        return Err(format!("{} is not a folder", path.display()));
    }
    if canonical == Path::new("/") {
        return Err("a coder run never works in / (the whole machine)".into());
    }
    let home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    if canonical == home {
        return Err("a coder run never works in the home folder itself: name a project inside it".into());
    }
    for own in own {
        let own = std::fs::canonicalize(own).unwrap_or_else(|_| own.clone());
        if canonical.starts_with(&own) || own.starts_with(&canonical) {
            return Err(format!("{} is KAgent's own folder (or holds it): a coder run never works there", canonical.display()));
        }
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_home_and_the_folders_of_kagent_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let (config, data, project) = (home.join(".config/kagent"), home.join(".local/share/kagent"), home.join("code/app"));
        for d in [&config, &data, &project, &data.join("sessions")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let own = [config.clone(), data.clone()];
        assert!(check(Path::new("/"), &home, &own).unwrap_err().contains("never works in /"));
        assert!(check(&home, &home, &own).unwrap_err().contains("home folder itself"));
        assert!(check(&config, &home, &own).unwrap_err().contains("KAgent's own folder"));
        assert!(check(&data.join("sessions"), &home, &own).unwrap_err().contains("KAgent's own"));
        assert!(check(&home.join(".config"), &home, &own).unwrap_err().contains("holds it"), "a folder above the config is refused");
        assert!(check(&dir.path().join("missing"), &home, &own).unwrap_err().contains("not a folder"));
        assert_eq!(check(&project, &home, &own).unwrap(), std::fs::canonicalize(&project).unwrap());
        // A link into KAgent's folder is the folder it points to.
        std::os::unix::fs::symlink(&config, home.join("code/link")).unwrap();
        assert!(check(&home.join("code/link"), &home, &own).is_err());
    }
}
