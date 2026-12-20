//! A repository as `GET /api/models/<id>?blobs=true` describes it (local-models.md section 10): its facts
//! and its model files, with the SHA-256 the Hub publishes for each. Parsers are pure and tolerant:
//! a field that is missing is `None`, an entry without a name is skipped.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Gated {
    No,
    Auto,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Model,
    /// The vision projector of a multimodal model (`mmproj`).
    Projector,
    /// The importance matrix a quantiser used (`imatrix`).
    Imatrix,
}

/// One `.gguf` of a repository, or one set of parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HubFile {
    /// The path in the repository (the first part of a split set).
    pub file: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub kind: Kind,
    pub quantisation: Option<String>,
    /// `Some(n)`: a set of n parts `-00001-of-0000n`; the size is the sum.
    pub parts: Option<u32>,
    /// The parts of a set, in order, each with its own size and hash (local-models.md section 13B.3); empty for one file.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shards: Vec<Shard>,
}

/// One part of a split set as the Hub lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shard {
    pub file: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub id: String,
    pub author: String,
    pub license: Option<String>,
    pub gated: Gated,
    pub base_models: Vec<String>,
    pub tags: Vec<String>,
    pub downloads: u64,
    pub likes: u64,
    pub last_modified: Option<String>,
    pub architecture: Option<String>,
    pub context_length: Option<u64>,
    /// `gguf.total` of the Hub: the parameter count.
    pub parameters: Option<u64>,
    pub files: Vec<HubFile>,
}

impl Repo {
    pub fn file(&self, name: &str) -> Option<&HubFile> {
        self.files.iter().find(|f| f.file == name)
    }
}

/// `author/repo`: the characters a Hub id has, no more.
pub fn valid_repo_id(id: &str) -> bool {
    let ok = |p: &str| !p.is_empty() && p.len() <= 96 && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    matches!(id.split_once('/'), Some((a, r)) if ok(a) && ok(r) && !r.contains('/') && !a.starts_with('.') && !r.starts_with('.'))
}

/// A repository from a link (`https://huggingface.co/author/repo/tree/main`) or `author/repo`.
pub fn repo_from_input(input: &str) -> Option<String> {
    let t = input.trim();
    let path = ["https://huggingface.co/", "http://huggingface.co/", "https://hf.co/", "huggingface.co/"].iter().find_map(|p| t.strip_prefix(p)).unwrap_or(t);
    let mut parts = path.split(['/', '?', '#']);
    let id = format!("{}/{}", parts.next()?, parts.next()?);
    valid_repo_id(&id).then_some(id)
}

/// `-00001-of-00004` at the end of a stem: `(stem without it, part, total)`.
pub fn split_part(name: &str) -> Option<(String, u32, u32)> {
    let stem = name.strip_suffix(".gguf").or_else(|| name.strip_suffix(".GGUF"))?;
    let (rest, total) = stem.rsplit_once("-of-")?;
    let (base, part) = rest.rsplit_once('-')?;
    let (part, total) = (part.parse::<u32>().ok()?, total.parse::<u32>().ok()?);
    (rest.len() - base.len() == 6 && part >= 1 && part <= total).then(|| (format!("{base}.gguf"), part, total))
}

/// The quantisation a file name carries (`Q4_K_M`, `IQ3_XXS`, `BF16`): the last token that looks like one.
pub fn quantisation_of(name: &str) -> Option<String> {
    let stem = name.rsplit('/').next().unwrap_or(name);
    let stem = stem.strip_suffix(".gguf").or_else(|| stem.strip_suffix(".GGUF")).unwrap_or(stem);
    let chars: Vec<char> = stem.chars().collect();
    let boundary = |i: usize| i == 0 || !chars[i - 1].is_ascii_alphanumeric();
    let mut found: Option<String> = None;
    let mut i = 0;
    while i < chars.len() {
        if boundary(i) {
            let rest: String = chars[i..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == '_').collect();
            let up = rest.to_ascii_uppercase();
            let quant = ["IQ", "TQ", "Q"].iter().any(|p| up.strip_prefix(p).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())));
            if quant || matches!(up.as_str(), "BF16" | "F16" | "F32" | "MXFP4" | "MXFP4_MOE") {
                found = Some(up);
                i += rest.chars().count().max(1);
                continue;
            }
        }
        i += 1;
    }
    found
}

/// Whether a quantisation is a full-precision one (never recommended).
pub fn is_full_precision(quant: Option<&str>) -> bool {
    quant.is_some_and(|q| matches!(q, "F16" | "BF16" | "F32"))
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn tag_values(tags: &[String], prefix: &str) -> Vec<String> {
    tags.iter().filter_map(|t| t.strip_prefix(prefix)).map(str::to_string).collect()
}

/// A repository from `GET /api/models/<id>?blobs=true`.
pub fn parse_repo(v: &Value) -> Result<Repo, String> {
    let id = text(v, "id").or_else(|| text(v, "modelId")).ok_or("the answer names no repository")?;
    let tags: Vec<String> = v.get("tags").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let card = v.get("cardData").filter(|c| c.is_object());
    let license = card.and_then(|c| c.get("license")).and_then(|l| l.as_str().map(str::to_string).or_else(|| l.as_array().and_then(|a| a.first()).and_then(Value::as_str).map(str::to_string))).or_else(|| tag_values(&tags, "license:").into_iter().next());
    let base_models = match card.and_then(|c| c.get("base_model")) {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => tag_values(&tags, "base_model:").into_iter().filter(|b| !b.contains(':')).collect(),
    };
    let gated = match v.get("gated") {
        Some(Value::String(s)) if s == "manual" => Gated::Manual,
        Some(Value::String(_)) | Some(Value::Bool(true)) => Gated::Auto,
        _ => Gated::No,
    };
    let gguf = v.get("gguf").filter(|g| g.is_object());
    let mut singles: Vec<HubFile> = Vec::new();
    let mut sets: Vec<SplitSet> = Vec::new();
    for s in v.get("siblings").and_then(Value::as_array).into_iter().flatten() {
        let Some(name) = text(s, "rfilename").filter(|n| n.to_ascii_lowercase().ends_with(".gguf")) else { continue };
        let size = s.get("size").and_then(Value::as_u64).or_else(|| s.pointer("/lfs/size").and_then(Value::as_u64)).unwrap_or(0);
        let sha = s.pointer("/lfs/sha256").and_then(Value::as_str).map(str::to_ascii_lowercase);
        if let Some((base, part, total)) = split_part(&name) {
            let dir = name.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
            let key = format!("{dir}{base}");
            match sets.iter_mut().find(|(k, _, _)| *k == key) {
                Some((_, ps, _)) => ps.push((part, name, size, sha)),
                None => sets.push((key, vec![(part, name, size, sha)], total)),
            }
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let kind = if lower.contains("mmproj") { Kind::Projector } else if lower.contains("imatrix") { Kind::Imatrix } else { Kind::Model };
        singles.push(HubFile { quantisation: quantisation_of(&name), file: name, size_bytes: size, sha256: sha, kind, parts: None, shards: Vec::new() });
    }
    for (key, mut parts, total) in sets {
        parts.sort_by_key(|p| p.0);
        let first = parts[0].1.clone();
        let size = parts.iter().map(|p| p.2).sum();
        let shards = parts.iter().map(|(_, file, size_bytes, sha256)| Shard { file: file.clone(), size_bytes: *size_bytes, sha256: sha256.clone() }).collect();
        singles.push(HubFile { quantisation: quantisation_of(&key), file: first, size_bytes: size, sha256: None, kind: Kind::Model, parts: Some(total.max(parts.len() as u32)), shards });
    }
    singles.sort_by(|a, b| a.size_bytes.cmp(&b.size_bytes).then_with(|| a.file.cmp(&b.file)));
    Ok(Repo {
        author: text(v, "author").unwrap_or_else(|| id.split('/').next().unwrap_or("").to_string()),
        license,
        gated,
        base_models,
        downloads: v.get("downloads").and_then(Value::as_u64).unwrap_or(0),
        likes: v.get("likes").and_then(Value::as_u64).unwrap_or(0),
        last_modified: text(v, "lastModified"),
        architecture: gguf.and_then(|g| text(g, "architecture")),
        context_length: gguf.and_then(|g| g.get("context_length")).and_then(Value::as_u64),
        parameters: gguf.and_then(|g| g.get("total")).and_then(Value::as_u64),
        tags,
        files: singles,
        id,
    })
}

type SplitSet = (String, Vec<(u32, String, u64, Option<String>)>, u32);

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDED: &str = include_str!("fixtures/repo.json");

    #[test]
    fn the_recorded_repository_parses_with_its_files_and_checksums() {
        let r = parse_repo(&serde_json::from_str(RECORDED).unwrap()).unwrap();
        assert_eq!((r.id.as_str(), r.author.as_str(), r.license.as_deref(), r.gated), ("mradermacher/Qwen3-VL-8B-GLM-4.7-Flash-Heretic-Uncensored-Thinking-GGUF", "mradermacher", Some("apache-2.0"), Gated::No));
        assert_eq!((r.architecture.as_deref(), r.context_length, r.parameters), (Some("qwen3vl"), Some(262144), Some(8_190_735_360)));
        assert_eq!(r.base_models, vec!["DavidAU/Qwen3-VL-8B-GLM-4.7-Flash-Heretic-Uncensored-Thinking"]);
        assert_eq!(r.files.len(), 14);
        let q4 = r.file("Qwen3-VL-8B-GLM-4.7-Flash-Heretic-Uncensored-Thinking.Q4_K_M.gguf").unwrap();
        assert_eq!((q4.size_bytes, q4.quantisation.as_deref(), q4.kind, q4.parts), (5_027_786_944, Some("Q4_K_M"), Kind::Model, None));
        assert_eq!(q4.sha256.as_ref().map(String::len), Some(64), "the LFS hash");
        let projectors = r.files.iter().filter(|f| f.kind == Kind::Projector).count();
        assert_eq!(projectors, 2, "mmproj files are companions, not models");
        assert!(r.files.windows(2).all(|w| w[0].size_bytes <= w[1].size_bytes), "smallest first");
    }

    #[test]
    fn quantisation_comes_from_the_last_token_that_looks_like_one() {
        let q = |n: &str| quantisation_of(n);
        assert_eq!(q("model-Q4_K_M.gguf").as_deref(), Some("Q4_K_M"));
        assert_eq!(q("gemma-4-12B-it-qat-q4_0-unquantized-heretic-v3.i1-Q4_1.gguf").as_deref(), Some("Q4_1"), "the file's own, not the QAT target in the name");
        assert_eq!(q("x/Qwen3-Coder-30B-A3B-Instruct-UD-Q4_K_XL.gguf").as_deref(), Some("Q4_K_XL"));
        assert_eq!(q("Huihui-GLM-4.7-Flash-abliterated.IQ3_XXS.gguf").as_deref(), Some("IQ3_XXS"));
        assert_eq!(q("llama-BF16.gguf").as_deref(), Some("BF16"));
        assert_eq!(q("GLM-4.7-Flash-abliterated.Q4_K-SPLIT.gguf").as_deref(), Some("Q4_K"));
        assert_eq!(q("Qwen3-8B.gguf"), None, "Qwen3 is not a quantisation");
        assert_eq!(q("model-Q8_0-00001-of-00003.gguf").as_deref(), Some("Q8_0"));
        assert!(is_full_precision(Some("BF16")) && !is_full_precision(Some("Q8_0")) && !is_full_precision(None));
    }

    #[test]
    fn split_sets_are_one_row_with_their_parts_and_a_summed_size() {
        let v = serde_json::json!({"id": "a/b", "siblings": [
            {"rfilename": "M-Q4_K_M-00002-of-00002.gguf", "size": 100, "lfs": {"sha256": "AA", "size": 100}},
            {"rfilename": "M-Q4_K_M-00001-of-00002.gguf", "size": 300, "lfs": {"sha256": "BB", "size": 300}},
            {"rfilename": "M-Q2_K.gguf", "size": 50, "lfs": {"sha256": "CC", "size": 50}},
            {"rfilename": "README.md"}, {"rfilename": "M.imatrix.gguf", "size": 5}]});
        let r = parse_repo(&v).unwrap();
        let set = r.files.iter().find(|f| f.parts.is_some()).unwrap();
        assert_eq!((set.file.as_str(), set.size_bytes, set.parts, set.quantisation.as_deref(), set.sha256.clone()), ("M-Q4_K_M-00001-of-00002.gguf", 400, Some(2), Some("Q4_K_M"), None));
        assert_eq!(set.shards.iter().map(|s| (s.file.as_str(), s.size_bytes, s.sha256.as_deref())).collect::<Vec<_>>(), vec![("M-Q4_K_M-00001-of-00002.gguf", 300, Some("bb")), ("M-Q4_K_M-00002-of-00002.gguf", 100, Some("aa"))], "each shard keeps its own size and hash, in order");
        assert_eq!(r.file("M-Q2_K.gguf").unwrap().sha256.as_deref(), Some("cc"), "lower-cased");
        assert_eq!(r.file("M.imatrix.gguf").unwrap().kind, Kind::Imatrix);
        assert_eq!(r.files.len(), 3);
        assert_eq!(split_part("a-00001-of-00004.gguf"), Some(("a.gguf".into(), 1, 4)));
        assert_eq!(split_part("a-1-of-4.gguf"), None);
        assert_eq!(split_part("a-00005-of-00004.gguf"), None);
    }

    #[test]
    fn gated_licence_and_a_sparse_answer() {
        let r = parse_repo(&serde_json::json!({"id": "meta/x", "gated": "manual", "tags": ["license:llama3.1", "base_model:meta/y", "base_model:quantized:meta/y"], "siblings": [{"rfilename": "x.gguf"}]})).unwrap();
        assert_eq!((r.gated, r.license.as_deref(), r.base_models.clone()), (Gated::Manual, Some("llama3.1"), vec!["meta/y".to_string()]));
        assert_eq!(r.files[0].size_bytes, 0, "no size known");
        assert_eq!(parse_repo(&serde_json::json!({"gated": "auto", "id": "a/b"})).unwrap().gated, Gated::Auto);
        assert!(parse_repo(&serde_json::json!({"private": true})).is_err());
        assert!(parse_repo(&serde_json::json!("nope")).is_err());
    }

    #[test]
    fn repository_ids_and_links() {
        assert!(valid_repo_id("unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF") && valid_repo_id("a/b.c_d-e"));
        for bad in ["", "a", "a/", "/b", "a/b/c", "../b", "a/..", "a b/c", ".a/b", "a/b;c"] {
            assert!(!valid_repo_id(bad), "{bad}");
        }
        assert_eq!(repo_from_input("https://huggingface.co/unsloth/Qwen3-GGUF/tree/main").as_deref(), Some("unsloth/Qwen3-GGUF"));
        assert_eq!(repo_from_input("  unsloth/Qwen3-GGUF ").as_deref(), Some("unsloth/Qwen3-GGUF"));
        assert_eq!(repo_from_input("https://huggingface.co/unsloth/Qwen3-GGUF?x=1").as_deref(), Some("unsloth/Qwen3-GGUF"));
        assert_eq!(repo_from_input("qwen coder"), None);
        assert_eq!(repo_from_input("https://evil.example/a/b"), None);

    }
}
