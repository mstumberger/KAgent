//! The release of llama.cpp, as data (local-models.md section 13F.5). Names, folders and addresses are BUILT from a checked tag and the
//! backend, never taken from an answer; the release API only contributes a size and a SHA-256 for a name KAgent built, and both are
//! checked. A missing, `null` or malformed digest refuses the install: there is no "trust on first use". Facts:
//! `plans/facts-llama-releases.md` (the asset names of b13435 and b13638, the workflow's top folders, GitHub's schema).

use serde::Serialize;
use serde_json::Value;

use super::Backend;
use crate::local_models::hub::Hub;

/// The repository of the official builds.
pub const REPO: &str = "ggml-org/llama.cpp";
/// Where the release API answers and where the files are (tests put a loopback fake in both).
pub const API: &str = "https://api.github.com";
pub const FILES: &str = "https://github.com";
/// The largest archive accepted (the largest real one is 594 MB, facts 1a).
pub const MAX_SIZE: u64 = 2 * 1024 * 1024 * 1024;

/// One of the two archives of a build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// `llama-<tag>-bin-ubuntu-<kind>.tar.gz`: the programs and libraries.
    Main,
    /// `cudart-llama-<tag>-bin-ubuntu-cuda-<label>-x64.tar.gz`: the CUDA runtime, CUDA builds only.
    Cudart,
}

/// An archive to fetch: its built name and address, and the size and SHA-256 it must have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub url: String,
}

/// `^b[0-9]{1,6}$`.
pub fn valid_tag(tag: &str) -> bool {
    tag.strip_prefix('b').is_some_and(|n| (1..=6).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The build number of a valid tag.
pub fn tag_number(tag: &str) -> Option<u32> {
    if valid_tag(tag) { tag[1..].parse().ok() } else { None }
}

/// The parts of a build of `backend`: the runtime only with CUDA.
pub fn parts(backend: Backend) -> &'static [Part] {
    if backend.cuda_label().is_some() { &[Part::Main, Part::Cudart] } else { &[Part::Main] }
}

/// The archive's name (facts 1a), or `None` for a tag that is not valid or a runtime of a build without CUDA.
pub fn asset_name(tag: &str, backend: Backend, part: Part) -> Option<String> {
    if !valid_tag(tag) {
        return None;
    }
    match part {
        Part::Main => Some(format!("llama-{tag}-bin-ubuntu-{}.tar.gz", backend.kind())),
        Part::Cudart => backend.cuda_label().map(|l| format!("cudart-llama-{tag}-bin-ubuntu-cuda-{l}-x64.tar.gz")),
    }
}

/// The one folder an archive holds (facts 3: the workflow's `--transform`).
pub fn top_folder(tag: &str, backend: Backend, part: Part) -> Option<String> {
    asset_name(tag, backend, part).map(|n| match part {
        Part::Main => format!("llama-{tag}"),
        Part::Cudart => n.trim_end_matches(".tar.gz").to_string(),
    })
}

/// The address of an archive, built: `<files>/ggml-org/llama.cpp/releases/download/<tag>/<name>`.
pub fn download_url(files: &str, tag: &str, name: &str) -> String {
    format!("{}/{REPO}/releases/download/{tag}/{name}", files.trim_end_matches('/'))
}

/// The tag, backend and part of a file name KAgent built, or `None` for any other name.
pub fn parse_name(file: &str) -> Option<(String, Backend, Part)> {
    let rest = file.strip_prefix("cudart-llama-").or_else(|| file.strip_prefix("llama-"))?;
    let tag = rest.split('-').next()?;
    Backend::ALL.iter().flat_map(|b| parts(*b).iter().map(move |p| (*b, *p))).find(|(b, p)| asset_name(tag, *b, *p).as_deref() == Some(file)).map(|(b, p)| (tag.to_string(), b, p))
}

/// The hex of a digest `sha256:<64 lower-case hex>`, or `None`.
pub fn sha256_of(digest: &str) -> Option<String> {
    let hex = digest.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then(|| hex.to_string())
}

/// An archive from a size and a digest, both checked.
pub fn checked(name: String, size: u64, digest: &str, url: String) -> Result<Asset, String> {
    if size == 0 || size > MAX_SIZE {
        return Err(format!("{name}: a size of {size} bytes is not accepted (at most 2 GiB): it is not installed"));
    }
    let sha256 = sha256_of(digest).ok_or_else(|| format!("GitHub publishes no SHA-256 for {name}: it is not installed"))?;
    Ok(Asset { name, size, sha256, url })
}

/// The archives of `backend` from the answer of `GET /repos/ggml-org/llama.cpp/releases/tags/<tag>`. Only the size and the digest of the
/// assets named exactly as built are read; every other field (a `browser_download_url` above all) is ignored.
pub fn parse_release(v: &Value, tag: &str, backend: Backend, files: &str) -> Result<Vec<Asset>, String> {
    if !valid_tag(tag) {
        return Err("that is not a build of llama.cpp (a tag is b and up to six digits)".into());
    }
    if v["tag_name"].as_str() != Some(tag) {
        return Err(format!("GitHub's answer is not the release {tag}"));
    }
    if v["draft"].as_bool() != Some(false) {
        return Err(format!("the release {tag} is a draft or does not say: it is not installed"));
    }
    let assets = v["assets"].as_array().ok_or_else(|| format!("GitHub's answer for {tag} lists no files"))?;
    parts(backend)
        .iter()
        .map(|part| {
            let name = asset_name(tag, backend, *part).ok_or("no such file")?;
            let found = assets.iter().filter(|a| a["name"].as_str() == Some(name.as_str())).collect::<Vec<_>>();
            let [a] = found.as_slice() else { return Err(format!("the release {tag} has no single file {name}")) };
            let size = a["size"].as_u64().ok_or_else(|| format!("{name}: GitHub gives no size"))?;
            let url = download_url(files, tag, &name);
            checked(name, size, a["digest"].as_str().unwrap_or_default(), url)
        })
        .collect()
}

/// The path of the release of `tag` on the API.
pub fn api_path(tag: &str) -> String {
    format!("/repos/{REPO}/releases/tags/{tag}")
}

/// The archives of `tag` for `backend` from the release API (one request, at most 1 MiB, no token).
pub async fn fetch(hub: &Hub, tag: &str, backend: Backend, files: &str) -> Result<Vec<Asset>, String> {
    if !valid_tag(tag) {
        return Err("that is not a build of llama.cpp (a tag is b and up to six digits)".into());
    }
    let answer = hub.get_json(&api_path(tag)).await.map_err(|e| format!("the release {tag} could not be read from GitHub: {}", e.to_string().replace("the Hub", "GitHub")))?;
    parse_release(&answer.value, tag, backend, files)
}

/// The newest build of the list `GET /repos/ggml-org/llama.cpp/releases?per_page=10`: the first release whose tag is a build tag and that
/// is not a draft (the "latest" release of this repository is a pseudo release with one text file, facts 1d). Only the tag is read.
pub fn newest_tag(list: &Value) -> Option<String> {
    list.as_array()?.iter().filter(|r| r["draft"].as_bool() == Some(false)).filter_map(|r| r["tag_name"].as_str()).find(|t| valid_tag(t)).map(str::to_string)
}

/// The path of the list `newest_tag` reads.
pub const LIST_PATH: &str = "/repos/ggml-org/llama.cpp/releases?per_page=10";

/// The newest build's tag from the API (one request, at most 1 MiB, no token).
pub async fn newest(hub: &Hub) -> Result<String, String> {
    let answer = hub.get_json(LIST_PATH).await.map_err(|e| format!("the list of releases could not be read from GitHub: {}", e.to_string().replace("the Hub", "GitHub")))?;
    newest_tag(&answer.value).ok_or_else(|| "GitHub's list of releases names no build of llama.cpp".to_string())
}

#[cfg(test)]
#[path = "tests_release.rs"]
mod tests;
