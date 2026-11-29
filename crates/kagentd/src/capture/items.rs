//! What each key created, for `GET /api/capture/:id` and for a retry with the same `clientId` (extension.md sections 6.1 and 9):
//! `<data>/capture-items.json`, mode 0600, the newest 1000 records.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const KEEP: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub key_id: String,
    pub action: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub ticket: Option<String>,
    #[serde(default)]
    pub conversation: Option<String>,
    #[serde(default)]
    pub memory: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    items: Vec<Item>,
}

pub struct Items {
    path: PathBuf,
    items: Mutex<Vec<Item>>,
}

impl Items {
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let items = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<File>(&t).ok()).map(|f| f.items).unwrap_or_default();
        Self { path, items: Mutex::new(items) }
    }

    pub fn add(&self, item: Item) -> Result<(), String> {
        let mut items = self.items.lock().unwrap();
        let mut next = items.clone();
        next.push(item);
        if next.len() > KEEP {
            next.drain(..next.len() - KEEP);
        }
        self.save(&next)?;
        *items = next;
        Ok(())
    }

    /// An item of this key, by id.
    pub fn get(&self, key_id: &str, id: &str) -> Option<Item> {
        self.items.lock().unwrap().iter().find(|i| i.id == id && i.key_id == key_id).cloned()
    }

    /// The item this key made for a `clientId`: a retry finds its first answer.
    pub fn by_client(&self, key_id: &str, client_id: &str) -> Option<Item> {
        self.items.lock().unwrap().iter().find(|i| i.key_id == key_id && i.client_id.as_deref() == Some(client_id)).cloned()
    }

    fn save(&self, items: &[Item]) -> Result<(), String> {
        let bytes = serde_json::to_vec(&File { items: items.to_vec() }).map_err(|e| e.to_string())?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = self.path.with_extension("tmp");
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
        f.write_all(&bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, key: &str, client: Option<&str>) -> Item {
        Item { id: id.into(), key_id: key.into(), action: "ticket".into(), created_at: Utc::now(), ticket: Some("KA-1".into()), conversation: None, memory: None, client_id: client.map(str::to_string) }
    }

    #[test]
    fn an_item_is_found_by_its_key_only_and_survives_a_restart_and_the_newest_thousand_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("capture-items.json");
        let items = Items::load(&path);
        items.add(item("c1", "k1", Some("u-1"))).unwrap();
        assert!(items.get("k1", "c1").is_some() && items.get("k2", "c1").is_none(), "another key's capture is not found");
        assert_eq!(items.by_client("k1", "u-1").unwrap().id, "c1");
        assert!(items.by_client("k2", "u-1").is_none());
        for i in 0..KEEP {
            items.add(item(&format!("n{i}"), "k1", None)).unwrap();
        }
        let again = Items::load(&path);
        assert!(again.get("k1", "c1").is_none() && again.get("k1", "n999").is_some());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
