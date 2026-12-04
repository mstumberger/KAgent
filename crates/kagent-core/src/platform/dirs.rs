//! Where the tools of a machine keep their caches and data (docs/specs/health.md section 7.2): the XDG variables and each tool's
//! own variable, read once into a value so a test can build one over a temporary home. No distro path is written here: a place is
//! the tool's documented default under the home, moved by the tool's own variable when the owner set it.

use std::path::{Path, PathBuf};

/// The folders the Disk page's cleanup groups look in. Every field is a candidate: it may not exist.
#[derive(Debug, Clone)]
pub struct Dirs {
    pub home: PathBuf,
    /// `XDG_CACHE_HOME`, else `~/.cache`.
    pub cache_home: PathBuf,
    /// `XDG_DATA_HOME`, else `~/.local/share`.
    pub data_home: PathBuf,
    /// `CARGO_HOME`, else `~/.cargo`.
    pub cargo_home: PathBuf,
    pub npm_cache: PathBuf,
    pub pnpm_store: PathBuf,
    pub yarn_cache: PathBuf,
    pub pip_cache: PathBuf,
    pub go_build: PathBuf,
    pub go_mod: PathBuf,
    pub gradle_caches: PathBuf,
    pub maven_repo: PathBuf,
    /// The Hugging Face hub cache.
    pub hf_hub: PathBuf,
}

/// A variable that holds an absolute path (a relative or empty one is ignored: it would depend on the working folder).
fn abs_var(read: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<PathBuf> {
    read(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

impl Dirs {
    /// From a variable reader (tests pass a map; `real` passes the process environment).
    pub fn from_vars(home: &Path, read: &dyn Fn(&str) -> Option<String>) -> Dirs {
        let var = |n: &str| abs_var(read, n);
        let cache_home = var("XDG_CACHE_HOME").unwrap_or_else(|| home.join(".cache"));
        let data_home = var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
        let gopath = var("GOPATH").unwrap_or_else(|| home.join("go"));
        let hf_home = var("HF_HOME").unwrap_or_else(|| cache_home.join("huggingface"));
        Dirs {
            home: home.to_path_buf(),
            cargo_home: var("CARGO_HOME").unwrap_or_else(|| home.join(".cargo")),
            npm_cache: var("npm_config_cache").unwrap_or_else(|| home.join(".npm")),
            pnpm_store: var("PNPM_HOME").map(|p| p.join("store")).unwrap_or_else(|| data_home.join("pnpm/store")),
            yarn_cache: cache_home.join("yarn"),
            pip_cache: var("PIP_CACHE_DIR").unwrap_or_else(|| cache_home.join("pip")),
            go_build: var("GOCACHE").unwrap_or_else(|| cache_home.join("go-build")),
            go_mod: var("GOMODCACHE").unwrap_or_else(|| gopath.join("pkg/mod")),
            gradle_caches: var("GRADLE_USER_HOME").unwrap_or_else(|| home.join(".gradle")).join("caches"),
            maven_repo: home.join(".m2/repository"),
            hf_hub: var("HF_HUB_CACHE").unwrap_or_else(|| hf_home.join("hub")),
            cache_home,
            data_home,
        }
    }

    pub fn real(home: &Path) -> Dirs {
        Dirs::from_vars(home, &|n| std::env::var(n).ok().filter(|v| !v.is_empty()))
    }

    /// The folders of the virtual machine managers in the user's own session (libvirt, GNOME Boxes, VirtualBox).
    pub fn vm_folders(&self) -> Vec<PathBuf> {
        vec![self.data_home.join("libvirt/images"), self.data_home.join("gnome-boxes/images"), self.home.join("VirtualBox VMs")]
    }

    /// Model folders of other programs.
    pub fn other_model_folders(&self) -> Vec<(&'static str, PathBuf)> {
        vec![("LM Studio", self.home.join(".lmstudio/models")), ("LM Studio", self.cache_home.join("lm-studio/models")), ("GPT4All", self.data_home.join("nomic.ai/GPT4All"))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn read(m: HashMap<&'static str, &'static str>) -> impl Fn(&str) -> Option<String> {
        move |n| m.get(n).map(|v| v.to_string())
    }

    #[test]
    fn defaults_are_under_the_home() {
        let d = Dirs::from_vars(Path::new("/h"), &read(HashMap::new()));
        assert_eq!(d.cargo_home, Path::new("/h/.cargo"));
        assert_eq!(d.go_mod, Path::new("/h/go/pkg/mod"));
        assert_eq!(d.hf_hub, Path::new("/h/.cache/huggingface/hub"));
        assert_eq!(d.pnpm_store, Path::new("/h/.local/share/pnpm/store"));
        assert_eq!(d.gradle_caches, Path::new("/h/.gradle/caches"));
    }

    #[test]
    fn the_tools_own_variables_move_a_place_and_a_relative_one_is_ignored() {
        let d = Dirs::from_vars(Path::new("/h"), &read(HashMap::from([("XDG_CACHE_HOME", "/c"), ("GOCACHE", "/g/b"), ("CARGO_HOME", "rel/cargo"), ("HF_HOME", "/hf"), ("GOPATH", "/gp")])));
        assert_eq!((d.cache_home.as_path(), d.go_build.as_path(), d.pip_cache.as_path()), (Path::new("/c"), Path::new("/g/b"), Path::new("/c/pip")));
        assert_eq!(d.cargo_home, Path::new("/h/.cargo"), "a relative CARGO_HOME is not trusted");
        assert_eq!((d.hf_hub.as_path(), d.go_mod.as_path()), (Path::new("/hf/hub"), Path::new("/gp/pkg/mod")));
    }
}
