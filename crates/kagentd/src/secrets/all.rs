//! Every entry of KAgent in the desktop keyring at once, for a backup with keys and for putting them back (backup.md section 5.1).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::{connect, delete, get, put, APP};

/// One entry. No `Debug`: its value belongs in no output.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub kind: String,
    pub id: String,
    pub label: String,
    pub value: String,
}

/// The rule of `attach`: an instance under `KAGENT_HOME` does not touch the keyring of the login.
pub fn uses_keyring() -> bool {
    std::env::var_os("KAGENT_HOME").is_none() || std::env::var_os("KAGENT_KEYRING").is_some()
}

fn attrs(k: &Kept) -> HashMap<&str, &str> {
    HashMap::from([("app", APP), ("kind", k.kind.as_str()), ("id", k.id.as_str())])
}

/// All of them; `None` when no keyring answers. A keyring that stays locked is an error.
pub async fn all() -> anyhow::Result<Option<Vec<Kept>>> {
    let Some(ss) = connect().await else { return Ok(None) };
    let col = ss.get_default_collection().await?;
    col.unlock().await?;
    let mut out = Vec::new();
    for item in col.search_items(HashMap::from([("app", APP)])).await? {
        let mut a = item.get_attributes().await?;
        let (Some(kind), Some(id)) = (a.remove("kind"), a.remove("id")) else { continue };
        out.push(Kept { kind, id, label: item.get_label().await?, value: String::from_utf8(item.get_secret().await?).map_err(|_| anyhow::anyhow!("an entry of the keyring is not text"))? });
    }
    out.sort_by(|a, b| (&a.kind, &a.id).cmp(&(&b.kind, &b.id)));
    Ok(Some(out))
}

/// What the keyring has under the name of `k` now.
pub async fn now(k: &Kept) -> anyhow::Result<Option<String>> {
    let ss = connect().await.ok_or_else(|| anyhow::anyhow!("no keyring answers"))?;
    get(&ss, attrs(k)).await
}

pub async fn keep(k: &Kept) -> anyhow::Result<()> {
    let ss = connect().await.ok_or_else(|| anyhow::anyhow!("no keyring answers"))?;
    delete(&ss, attrs(k)).await?;
    put(&ss, &k.label, attrs(k), &k.value).await
}

/// Remove the entry under the name of `k`; it is no error when there is none.
pub async fn forget(k: &Kept) -> anyhow::Result<()> {
    let ss = connect().await.ok_or_else(|| anyhow::anyhow!("no keyring answers"))?;
    delete(&ss, attrs(k)).await
}

/// Whether a keyring answers now.
pub async fn answers() -> bool {
    uses_keyring() && connect().await.is_some()
}
