//! What can be installed for the local speech engines (local-speech.md section 2.2): `engines.json`, shipped inside the binary. Per
//! engine the program KAgent only detects, its licence and how to install it; per choice (a whisper model, a Piper voice) its licence and
//! its files, each one plain file at one exact https address of huggingface.co with a size cap. Nothing in it is ever unpacked.

use serde::{Deserialize, Serialize};

const FILE: &str = include_str!("engines.json");
/// Where every file of the catalog comes from.
pub const HOST: &str = "https://huggingface.co";
/// The largest file the catalog may name.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Licence {
    pub name: String,
    /// KAgent's line, from the facts: not the licence text.
    pub summary: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileSpec {
    pub name: String,
    /// The size the project's page shows, as text (no exact size is published).
    pub documented: String,
    pub max_bytes: u64,
    /// The published SHA-256, lower-case hex; `None`: none is published, the first download's is recorded.
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Choice {
    pub id: String,
    /// The folder of the choice below the repository (Piper's voices), empty for a file at its top.
    #[serde(default)]
    pub path: String,
    pub licence: Licence,
    pub files: Vec<FileSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Engine {
    /// `whisper` or `piper`: the folder under `<data>/speech/` and the `api` of the speech catalog.
    pub id: String,
    /// The id of the speech provider (`local-whisper`, `local-piper`).
    pub provider: String,
    pub name: String,
    /// What the owner installs and types the path of.
    pub program: String,
    pub project_url: String,
    /// How to install the program (KAgent downloads none).
    pub install: String,
    pub licence: Licence,
    /// The https address every file of the engine is under.
    pub repository: String,
    pub choices: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RedirectPattern {
    pub prefix: String,
    pub domain: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Catalog {
    pub engines: Vec<Engine>,
    /// The hosts a redirect of the Hub may go to (local-models.md section 10): exact names, and `<prefix>*.<domain>`.
    pub redirect_hosts: Vec<String>,
    pub redirect_patterns: Vec<RedirectPattern>,
}

impl Choice {
    pub fn file(&self, name: &str) -> Option<&FileSpec> {
        self.files.iter().find(|f| f.name == name)
    }
}

impl Engine {
    pub fn choice(&self, id: &str) -> Option<&Choice> {
        self.choices.iter().find(|c| c.id == id)
    }

    /// The address of one file of a choice.
    pub fn url(&self, choice: &Choice, file: &FileSpec) -> String {
        format!("{}{}{}", self.repository, choice.path, file.name)
    }
}

impl Catalog {
    /// The shipped catalog, validated (a bad entry panics here and in its test, never at a download).
    pub fn shipped() -> Self {
        let c: Catalog = serde_json::from_str(FILE).expect("engines.json is valid JSON");
        c.validate().expect("engines.json follows local-speech.md section 2.2");
        c
    }

    /// The same catalog with `https://huggingface.co` replaced by `host` (a fake server of a test, or the debug seam
    /// `KAGENT_FAKE_SPEECH_HOST`). Only the scheme and the host change; every path stays.
    pub fn on_host(mut self, host: &str) -> Self {
        let host = host.trim_end_matches('/');
        for e in &mut self.engines {
            if let Some(rest) = e.repository.strip_prefix(HOST) {
                e.repository = format!("{host}{rest}");
            }
        }
        self
    }

    pub fn engine(&self, id: &str) -> Option<&Engine> {
        self.engines.iter().find(|e| e.id == id)
    }

    /// The engine of a speech provider id.
    pub fn of_provider(&self, provider: &str) -> Option<&Engine> {
        self.engines.iter().find(|e| e.provider == provider)
    }

    /// Every file address of the catalog: the only first requests a download may make.
    pub fn urls(&self) -> Vec<String> {
        self.engines.iter().flat_map(|e| e.choices.iter().flat_map(move |c| c.files.iter().map(move |f| e.url(c, f)))).collect()
    }

    /// Whether a redirect may go to `host`.
    pub fn redirect_allowed(&self, host: &str) -> bool {
        let h = host.trim_end_matches('.').to_ascii_lowercase();
        self.redirect_hosts.contains(&h) || self.redirect_patterns.iter().any(|p| h.ends_with(&format!(".{}", p.domain)) && h.starts_with(&p.prefix) && !h[..h.len() - p.domain.len() - 1].contains('.'))
    }

    /// The rules of local-speech.md section 2.2.
    pub fn validate(&self) -> Result<(), String> {
        for e in &self.engines {
            if !matches!(e.id.as_str(), "whisper" | "piper") {
                return Err(format!("engine '{}' is not whisper or piper", e.id));
            }
            let entry = kagent_providers::voice::catalog::find(&e.provider).ok_or_else(|| format!("{}: no speech provider {}", e.id, e.provider))?;
            if entry.api != e.id {
                return Err(format!("{}: the provider {} has api {}", e.id, e.provider, entry.api));
            }
            let ok_repo = e.repository.starts_with(&format!("{HOST}/")) && e.repository.ends_with("/resolve/main/") && !e.repository.contains("..");
            if !ok_repo {
                return Err(format!("{}: the repository is not an https address of huggingface.co ending in /resolve/main/", e.id));
            }
            for l in std::iter::once(&e.licence).chain(e.choices.iter().map(|c| &c.licence)) {
                if l.name.trim().is_empty() || l.summary.trim().is_empty() || !l.url.starts_with("https://") {
                    return Err(format!("{}: a licence needs a name, a line and an https link", e.id));
                }
            }
            // The choices are exactly the fixed list of the speech catalog (the models of whisper, the voices of Piper).
            let fixed = if e.id == "whisper" { &entry.stt_models } else { &entry.voices };
            let ids: Vec<&String> = e.choices.iter().map(|c| &c.id).collect();
            if ids.len() != fixed.len() || fixed.iter().any(|f| !ids.contains(&f)) {
                return Err(format!("{}: the choices are not the fixed list of {}", e.id, e.provider));
            }
            for c in &e.choices {
                plain_name(&c.id).map_err(|w| format!("{}/{}: {w}", e.id, c.id))?;
                let path_ok = c.path.is_empty() || (c.path.ends_with('/') && c.path.trim_end_matches('/').split('/').all(|p| plain_name(p).is_ok()));
                if !path_ok || c.files.is_empty() {
                    return Err(format!("{}/{}: a path of plain folder names ending in /, and at least one file", e.id, c.id));
                }
                for f in &c.files {
                    plain_name(&f.name).map_err(|w| format!("{}/{}/{}: {w}", e.id, c.id, f.name))?;
                    if f.max_bytes == 0 || f.max_bytes > MAX_FILE_BYTES {
                        return Err(format!("{}: maxBytes must be above 0 and at most 2 GB", f.name));
                    }
                    if f.sha256.as_deref().is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) {
                        return Err(format!("{}: a sha256 is 64 lower-case hex characters", f.name));
                    }
                }
            }
        }
        Ok(())
    }
}

/// One plain file or folder name: no `/`, no `..`, no leading dot, no control character, 1 to 128 characters.
pub fn plain_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 128 {
        return Err("a name of 1 to 128 characters".into());
    }
    if name.contains('/') || name.contains('\\') || name.starts_with('.') || name.contains("..") || name.chars().any(char::is_control) {
        return Err(format!("'{name}' is not one plain name (no /, no .., no leading dot)"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_catalog_is_valid_and_has_the_facts_files() {
        let c = Catalog::shipped();
        let w = c.engine("whisper").unwrap();
        assert_eq!(w.choices.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["base", "tiny", "small", "medium"]);
        assert_eq!(w.url(w.choice("base").unwrap(), &w.choice("base").unwrap().files[0]), "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin");
        assert_eq!(w.licence.name, "MIT");
        let p = c.engine("piper").unwrap();
        assert!(p.licence.name == "GPL-3.0" && p.licence.summary.contains("not linking"), "the GPL is said plainly");
        let artur = p.choice("sl_SI-artur-medium").unwrap();
        assert_eq!(artur.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["sl_SI-artur-medium.onnx", "sl_SI-artur-medium.onnx.json", "MODEL_CARD"]);
        assert_eq!(p.url(artur, &artur.files[0]), "https://huggingface.co/rhasspy/piper-voices/resolve/main/sl/sl_SI/artur/medium/sl_SI-artur-medium.onnx");
        assert!(p.choice("en_US-lessac-medium").unwrap().licence.summary.contains("no commercial use"));
        assert!(c.urls().iter().all(|u| u.starts_with("https://huggingface.co/")) && c.urls().len() == 9);
        assert!(c.engines.iter().flat_map(|e| &e.choices).flat_map(|c| &c.files).all(|f| f.sha256.is_none()), "no checksum is published (facts A.14, B.30)");
    }

    #[test]
    fn a_name_that_leaves_its_folder_or_an_address_elsewhere_is_refused() {
        for bad in ["", "../x", "a/b", ".hidden", "a\\b", "x\ny", "..", &"a".repeat(129)] {
            assert!(plain_name(bad).is_err(), "{bad:?}");
        }
        for ok in ["ggml-base.bin", "MODEL_CARD", "sl_SI-artur-medium.onnx.json"] {
            assert!(plain_name(ok).is_ok(), "{ok}");
        }
        let edit = |f: &dyn Fn(&mut Catalog)| {
            let mut c = Catalog::shipped();
            f(&mut c);
            c.validate()
        };
        assert!(edit(&|c| c.engines[0].choices[0].files[0].name = "../../.bashrc".into()).is_err());
        assert!(edit(&|c| c.engines[0].choices[0].files[0].name = "/etc/passwd".into()).is_err());
        assert!(edit(&|c| c.engines[1].choices[0].path = "sl/../../x/".into()).is_err());
        assert!(edit(&|c| c.engines[0].repository = "http://huggingface.co/ggerganov/whisper.cpp/resolve/main/".into()).is_err());
        assert!(edit(&|c| c.engines[0].repository = "https://evil.example/ggerganov/whisper.cpp/resolve/main/".into()).is_err());
        assert!(edit(&|c| c.engines[0].choices[0].files[0].max_bytes = 0).is_err());
        assert!(edit(&|c| c.engines[0].choices[0].files[0].sha256 = Some("ABC".into())).is_err());
        assert!(edit(&|c| c.engines[0].choices.pop().map(|_| ()).unwrap_or(())).is_err(), "the choices are the fixed list");
        assert!(edit(&|c| c.engines[1].choices[0].licence.url = "http://x".into()).is_err());
    }

    #[test]
    fn redirects_go_only_to_the_documented_file_hosts() {
        let c = Catalog::shipped();
        for ok in ["cas-bridge.xethub.hf.co", "cdn-lfs.huggingface.co", "cdn-lfs-us-1.hf.co", "CDN-LFS.hf.co"] {
            assert!(c.redirect_allowed(ok), "{ok}");
        }
        for bad in ["huggingface.co", "evil.example", "cdn-lfs.huggingface.co.evil.example", "x.cdn-lfs.hf.co", "cdn-lfs.a.hf.co", "cas-bridge.xethub.hf.co.evil", "hf.co"] {
            assert!(!c.redirect_allowed(bad), "{bad}");
        }
        let moved = Catalog::shipped().on_host("http://127.0.0.1:9");
        assert!(moved.urls().iter().all(|u| u.starts_with("http://127.0.0.1:9/ggerganov/") || u.starts_with("http://127.0.0.1:9/rhasspy/")));
    }
}
