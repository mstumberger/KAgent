//! Docker and Podman output as the Disk page reads it (docs/specs/health.md section 7.2): JSON lines (`--format '{{json .}}'`) or a JSON
//! array (podman). Tolerant of both tools' field names. Pure functions; the fixtures are in `samples.rs`.

use serde_json::Value;

use crate::health::parse::parse_size;

/// Rows of JSON lines, a JSON array, or one object. Empty text is no rows.
pub fn rows(out: &str) -> Result<Vec<Value>, String> {
    let t = out.trim();
    if t.is_empty() {
        return Ok(vec![]);
    }
    if t.starts_with('[') {
        return serde_json::from_str(t).map_err(|e| format!("not JSON: {e}"));
    }
    if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(t) {
        return Ok(vec![v]);
    }
    t.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).map_err(|e| format!("not JSON: {e}"))).collect()
}

/// The first of `keys` that is a string, or a list of strings joined with a comma.
pub fn text(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|k| match v.get(*k)? {
            Value::String(s) => Some(s.clone()),
            Value::Array(a) => Some(a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(",")),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .unwrap_or_default()
}

/// A size as a number of bytes (podman) or as docker's text: `1.23GB`, `0B (virtual 1.2GB)`. Negative or missing is `None`.
pub fn size(v: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|k| match v.get(*k)? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => parse_size(s.split_whitespace().next().unwrap_or("")),
        _ => None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    pub created: String,
}

fn short(id: &str) -> String {
    id.trim_start_matches("sha256:").chars().take(12).collect()
}

pub fn parse_images(out: &str) -> Result<Vec<Image>, String> {
    Ok(rows(out)?
        .iter()
        .filter(|r| r.get("Dangling").and_then(Value::as_bool).unwrap_or(true))
        .filter_map(|r| {
            let id = short(&text(r, &["ID", "Id"]));
            (!id.is_empty()).then(|| Image { id, name: text(r, &["Repository", "Names"]), bytes: size(r, &["Size"]).unwrap_or(0), created: text(r, &["CreatedSince", "CreatedAt", "Created"]) })
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub status: String,
    pub bytes: u64,
}

/// A container that is not running: `Exited`, `Created`, `Dead` (docker's `Status`), `exited`, `created`, `stopped` (podman's `State`).
pub fn stopped(status: &str) -> bool {
    let s = status.trim().to_ascii_lowercase();
    ["exited", "created", "dead", "stopped", "configured"].iter().any(|p| s.starts_with(p))
}

pub fn parse_containers(out: &str) -> Result<Vec<Container>, String> {
    Ok(rows(out)?
        .iter()
        .filter_map(|r| {
            let id = short(&text(r, &["ID", "Id"]));
            let status = if r.get("Status").is_some() { text(r, &["Status"]) } else { text(r, &["State"]) };
            (!id.is_empty() && stopped(&status)).then(|| Container { id, name: text(r, &["Names"]), image: text(r, &["Image"]), status, bytes: size(r, &["Size"]).unwrap_or(0) })
        })
        .collect())
}

/// What the containers (all of them, running or not) refer to: image names or ids, and the volumes they mount.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Refs {
    pub images: Vec<String>,
    pub mounts: Vec<String>,
    /// `(image, container name)`, to say which container uses an image.
    pub users: Vec<(String, String)>,
}

pub fn parse_refs(out: &str) -> Result<Refs, String> {
    let mut refs = Refs::default();
    for r in rows(out)? {
        let image = text(&r, &["Image", "ImageID"]);
        let name = text(&r, &["Names"]);
        for img in [text(&r, &["Image"]), text(&r, &["ImageID"])].into_iter().filter(|i| !i.is_empty()) {
            refs.images.push(img.trim_start_matches("sha256:").to_string());
        }
        if !image.is_empty() {
            refs.users.push((image.trim_start_matches("sha256:").to_string(), name));
        }
        refs.mounts.extend(text(&r, &["Mounts"]).split(',').map(|m| m.trim().to_string()).filter(|m| !m.is_empty()));
    }
    Ok(refs)
}

/// An image id (12 hex) is used by a container when a container's image text is a prefix of it, or it of the text.
pub fn image_user<'a>(id: &str, refs: &'a Refs) -> Option<&'a str> {
    refs.users.iter().find(|(img, _)| img.len() >= 6 && (id.starts_with(img.as_str()) || img.starts_with(id))).map(|(_, name)| name.as_str())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Volume {
    pub name: String,
    pub bytes: Option<u64>,
    pub refs: u64,
    pub mountpoint: String,
}

/// `docker system df -v --format '{{json .}}'`: one object with a `Volumes` array. `None` when the output has no such array (the caller falls
/// back to `volume ls`).
pub fn parse_volumes_df(out: &str) -> Option<Vec<Volume>> {
    let all = rows(out).ok()?;
    let vols = all.iter().find_map(|o| o.get("Volumes")?.as_array().cloned())?;
    Some(
        vols.iter()
            .map(|v| {
                let usage = v.get("UsageData");
                let bytes = usage.and_then(|u| u.get("Size")).and_then(Value::as_i64).filter(|s| *s >= 0).map(|s| s as u64).or_else(|| size(v, &["Size"]));
                let refs = usage.and_then(|u| u.get("RefCount")).and_then(Value::as_i64).filter(|r| *r >= 0).map(|r| r as u64).or_else(|| text(v, &["Links"]).parse().ok()).unwrap_or(0);
                Volume { name: text(v, &["Name"]), bytes, refs, mountpoint: text(v, &["Mountpoint"]) }
            })
            .filter(|v| !v.name.is_empty())
            .collect(),
    )
}

/// `volume ls --format ...`: names only (sizes unknown). `refs` is unknown (0): the caller checks the containers' mounts.
pub fn parse_volume_ls(out: &str) -> Result<Vec<Volume>, String> {
    Ok(rows(out)?.iter().map(|v| Volume { name: text(v, &["Name"]), bytes: None, refs: 0, mountpoint: text(v, &["Mountpoint"]) }).filter(|v| !v.name.is_empty()).collect())
}

/// The reclaimable bytes of the `Build Cache` row of `system df --format '{{json .}}'`.
pub fn build_cache_bytes(out: &str) -> Option<u64> {
    let all = rows(out).ok()?;
    let row = all.iter().find(|r| text(r, &["Type"]) == "Build Cache")?;
    size(row, &["Reclaimable"])
}

/// True when the CLI refused for want of access to the daemon.
pub fn access_denied(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    ["permission denied", "cannot connect to the docker daemon", "is the docker daemon running", "got permission denied", "connect: no such file or directory"].iter().any(|p| t.contains(p))
}
