//! The environment of KAgent's llama.cpp router (models-folder.md section 3, "The llama.cpp router finds nothing but the presets"): the
//! allow list of `coders::env`, without the cache folder of the user, and with every cache variable llama.cpp reads pointing at an
//! empty folder of KAgent's own. So the router has no cache to list, autoload from or download into: only the presets.

use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

/// The cache variables llama.cpp reads (b13579's `libllama-common.so` names these, read with `strings`): each points at the empty
/// folder.
pub const CACHE_VARS: [&str; 3] = ["LLAMA_CACHE", "HF_HUB_CACHE", "HF_HOME"];

/// Never passed: the user's cache folder, below which llama.cpp would look when no cache variable is set.
pub const DROPPED: [&str; 1] = ["XDG_CACHE_HOME"];

/// The router's environment from `vars` (the daemon's).
pub fn router_env(vars: impl IntoIterator<Item = (String, String)>, no_cache: &Path) -> Vec<(String, String)> {
    let vars = vars.into_iter().filter(|(k, _)| !DROPPED.contains(&k.as_str()) && !CACHE_VARS.contains(&k.as_str()));
    let extra: Vec<(String, String)> = CACHE_VARS.iter().map(|k| (k.to_string(), no_cache.display().to_string())).collect();
    crate::coders::env::build(vars, &extra)
}

/// The empty folder: made 0700 when missing; it must be a real folder (not a link) that holds no file at any depth, else the router is
/// not started. Nothing of KAgent writes there, so a file in it came from somewhere else.
pub fn ready_no_cache(dir: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return std::fs::DirBuilder::new().mode(0o700).create(dir).map_err(|e| format!("{} could not be made ({e})", dir.display())); // not a program
        }
        Err(e) => return Err(format!("{} cannot be read ({e})", dir.display())),
        Ok(m) if !m.file_type().is_dir() => return Err(format!("{} is not a folder: KAgent's router keeps no cache; remove it", dir.display())),
        Ok(_) => {}
    }
    let mut todo = vec![(dir.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    while let Some((d, depth)) = todo.pop() {
        let entries = std::fs::read_dir(&d).map_err(|e| format!("{} cannot be read ({e})", d.display()))?;
        for e in entries {
            let e = e.map_err(|e| format!("{} cannot be read ({e})", d.display()))?;
            seen += 1;
            let t = e.file_type().map_err(|e| format!("{} cannot be read ({e})", d.display()))?;
            if !t.is_dir() || depth >= 8 || seen > 1000 {
                return Err(format!("{} holds files: KAgent's router keeps no cache there; remove them", dir.display()));
            }
            todo.push((e.path(), depth + 1));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_router_gets_an_empty_cache_and_never_the_users() {
        let vars = [("PATH", "/bin"), ("HOME", "/h"), ("XDG_CACHE_HOME", "/h/.cache"), ("LLAMA_CACHE", "/h/.cache/llama.cpp"), ("HF_HOME", "/h/.cache/huggingface"), ("HF_HUB_CACHE", "/h/hub"), ("HF_TOKEN", "t"), ("LLAMA_ARG_MODELS_DIR", "/h/m"), ("LLAMA_ARG_HF_REPO", "a/b"), ("LLAMA_ARG_MODEL_URL", "http://x")];
        let env = router_env(vars.iter().map(|(k, v)| (k.to_string(), v.to_string())), Path::new("/d/models/router-no-cache"));
        for k in CACHE_VARS {
            let got: Vec<&str> = env.iter().filter(|(n, _)| n == k).map(|(_, v)| v.as_str()).collect();
            assert_eq!(got, ["/d/models/router-no-cache"], "{k}");
        }
        for k in ["XDG_CACHE_HOME", "HF_TOKEN", "LLAMA_ARG_MODELS_DIR", "LLAMA_ARG_HF_REPO", "LLAMA_ARG_MODEL_URL"] {
            assert!(!env.iter().any(|(n, _)| n == k), "{k} never passes: {env:?}");
        }
        assert!(!env.iter().any(|(_, v)| v.starts_with("/h/.cache") || v == "/h/hub"), "{env:?}");
        assert!(env.iter().any(|(n, _)| n == "PATH"));
    }

    #[test]
    fn the_empty_folder_is_made_private_and_a_file_in_it_stops_the_start() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("router-no-cache");
        ready_no_cache(&d).unwrap();
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        ready_no_cache(&d).expect("empty folders inside are no cache");
        std::fs::write(d.join("a/b/m.gguf"), b"GGUF").unwrap();
        let e = ready_no_cache(&d).unwrap_err();
        assert!(e.contains("holds files"), "{e}");
        std::fs::remove_file(d.join("a/b/m.gguf")).unwrap();
        std::os::unix::fs::symlink(t.path(), d.join("a/out")).unwrap();
        assert!(ready_no_cache(&d).unwrap_err().contains("holds files"), "a link is not a folder");
        let link = t.path().join("linked");
        std::os::unix::fs::symlink(t.path(), &link).unwrap();
        assert!(ready_no_cache(&link).unwrap_err().contains("not a folder"), "the folder itself is never a link");
    }
}
