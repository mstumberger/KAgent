//! The environment of KAgent's llama.cpp router (models-folder.md section 3, "The llama.cpp router finds nothing but the presets"): the
//! allow list of `coders::env`, without the cache folder of the user, and with every cache variable llama.cpp reads pointing at an
//! empty folder of KAgent's own. So the router has no cache to list, autoload from or download into: only the presets.

use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

/// The cache variables llama.cpp reads (b13579's `libllama-common.so` names these, read with `strings`): each points at the empty
/// folder.
pub const CACHE_VARS: [&str; 3] = ["LLAMA_CACHE", "HF_HUB_CACHE", "HF_HOME"];

/// The user's cache folder, below which a lookup of llama.cpp that none of `CACHE_VARS` covers would land (`$XDG_CACHE_HOME`, else
/// `$HOME/.cache`): it points at a second folder of KAgent's own (`ready_xdg`), never at the user's.
pub const XDG_VAR: &str = "XDG_CACHE_HOME";

/// The router's environment from `vars` (the daemon's): the cache variables at `no_cache`, `XDG_CACHE_HOME` at `xdg`.
pub fn router_env(vars: impl IntoIterator<Item = (String, String)>, no_cache: &Path, xdg: &Path) -> Vec<(String, String)> {
    let vars = vars.into_iter().filter(|(k, _)| k != XDG_VAR && !CACHE_VARS.contains(&k.as_str()));
    let mut extra: Vec<(String, String)> = CACHE_VARS.iter().map(|k| (k.to_string(), no_cache.display().to_string())).collect();
    extra.push((XDG_VAR.to_string(), xdg.display().to_string()));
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

/// A file of this name or size is a model (or part of one): llama.cpp's cache files (`<author>_<repo>_<file>.gguf`, `.etag`), a
/// Hugging Face cache (`models--*`, `blobs`, `snapshots`), a download in progress, and anything big.
fn is_model_like(path_parts: &[String], size: u64) -> bool {
    const EXT: [&str; 11] = ["gguf", "ggml", "bin", "safetensors", "onnx", "pt", "pth", "ckpt", "incomplete", "part", "etag"];
    const BIG: u64 = 64 * 1024 * 1024;
    let name = path_parts.last().map(|n| n.to_ascii_lowercase()).unwrap_or_default();
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_default();
    size >= BIG || EXT.contains(&ext.as_str()) || path_parts.iter().any(|p| p.starts_with("models--") || p == "blobs" || p == "snapshots")
}

/// The second private folder (`XDG_CACHE_HOME` of the router): made 0700 when missing; it must be a real folder (not a link) and hold no
/// model file at any depth. Other small files are tolerated: a driver's shader cache or a file llama-server writes by itself (not
/// confirmed on the real build) must not stop every later start. Reads at most 20,000 entries.
pub fn ready_xdg(dir: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return std::fs::DirBuilder::new().mode(0o700).create(dir).map_err(|e| format!("{} could not be made ({e})", dir.display())); // not a program
        }
        Err(e) => return Err(format!("{} cannot be read ({e})", dir.display())),
        Ok(m) if !m.file_type().is_dir() => return Err(format!("{} is not a folder: KAgent's router keeps no cache; remove it", dir.display())),
        Ok(_) => {}
    }
    let held = |why: &str| format!("{} holds a model file ({why}): KAgent's router keeps no cache there; remove it", dir.display());
    let mut todo: Vec<(std::path::PathBuf, Vec<String>)> = vec![(dir.to_path_buf(), Vec::new())];
    let mut seen = 0usize;
    while let Some((d, parts)) = todo.pop() {
        let entries = std::fs::read_dir(&d).map_err(|e| format!("{} cannot be read ({e})", d.display()))?;
        for e in entries {
            let e = e.map_err(|e| format!("{} cannot be read ({e})", d.display()))?;
            seen += 1;
            if seen > 20_000 {
                return Ok(());
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let mut here = parts.clone();
            here.push(name.clone());
            let t = e.file_type().map_err(|e| format!("{} cannot be read ({e})", d.display()))?;
            if t.is_symlink() {
                return Err(held("a link"));
            }
            if t.is_dir() {
                if parts.len() < 8 {
                    todo.push((e.path(), here));
                }
                continue;
            }
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            if is_model_like(&here, size) {
                return Err(held(&here.join("/")));
            }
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
        let env = router_env(vars.iter().map(|(k, v)| (k.to_string(), v.to_string())), Path::new("/d/models/router-no-cache"), Path::new("/d/models/router-xdg"));
        for k in CACHE_VARS {
            let got: Vec<&str> = env.iter().filter(|(n, _)| n == k).map(|(_, v)| v.as_str()).collect();
            assert_eq!(got, ["/d/models/router-no-cache"], "{k}");
        }
        let xdg: Vec<&str> = env.iter().filter(|(n, _)| n == XDG_VAR).map(|(_, v)| v.as_str()).collect();
        assert_eq!(xdg, ["/d/models/router-xdg"], "the user's cache folder never reaches the child");
        for k in ["HF_TOKEN", "LLAMA_ARG_MODELS_DIR", "LLAMA_ARG_HF_REPO", "LLAMA_ARG_MODEL_URL"] {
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

    #[test]
    fn the_second_folder_refuses_a_model_file_and_tolerates_a_small_other_file() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("router-xdg");
        ready_xdg(&d).unwrap();
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::create_dir_all(d.join("mesa_shader_cache/ab")).unwrap();
        std::fs::write(d.join("mesa_shader_cache/ab/index"), b"x").unwrap();
        std::fs::write(d.join("llama-server.log"), b"a few lines").unwrap();
        ready_xdg(&d).expect("a small file that is no model never stops a start");
        std::fs::create_dir_all(d.join("llama.cpp")).unwrap();
        std::fs::write(d.join("llama.cpp/a_b_m.gguf"), b"GGUF").unwrap();
        let e = ready_xdg(&d).unwrap_err();
        assert!(e.contains("holds a model file") && e.contains("llama.cpp/a_b_m.gguf"), "{e}");
        std::fs::remove_file(d.join("llama.cpp/a_b_m.gguf")).unwrap();
        std::fs::create_dir_all(d.join("huggingface/hub/models--a--b/blobs")).unwrap();
        std::fs::write(d.join("huggingface/hub/models--a--b/blobs/0f"), b"x").unwrap();
        assert!(ready_xdg(&d).unwrap_err().contains("holds a model file"), "a Hugging Face cache layout");
        std::fs::remove_dir_all(d.join("huggingface")).unwrap();
        std::os::unix::fs::symlink(t.path(), d.join("out")).unwrap();
        assert!(ready_xdg(&d).unwrap_err().contains("a link"));
        std::fs::remove_file(d.join("out")).unwrap();
        let link = t.path().join("linked");
        std::os::unix::fs::symlink(t.path(), &link).unwrap();
        assert!(ready_xdg(&link).unwrap_err().contains("not a folder"));
    }
}
