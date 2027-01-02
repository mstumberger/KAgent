//! Every entry of KAgent in the desktop keyring at once, for a backup with keys and for putting them back (backup.md section 5.1).

use std::collections::HashMap;

use secret_service::SecretService;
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
    uses(std::env::var_os("KAGENT_HOME").is_some(), std::env::var_os("KAGENT_KEYRING").is_some())
}

fn uses(own_home: bool, asked_for: bool) -> bool {
    !own_home || asked_for
}

/// The keyring, for an instance that may use it: the one way of this file to it, so an instance under `KAGENT_HOME` (a test, a copy
/// that is tried out) neither reads, writes nor unlocks the keyring of the login, whichever function is called.
async fn reach() -> Option<SecretService<'static>> {
    if uses_keyring() {
        connect().await
    } else {
        None
    }
}

fn attrs(k: &Kept) -> HashMap<&str, &str> {
    HashMap::from([("app", APP), ("kind", k.kind.as_str()), ("id", k.id.as_str())])
}

/// All of them; `None` when no keyring answers. A keyring that stays locked is an error.
pub async fn all() -> anyhow::Result<Option<Vec<Kept>>> {
    let Some(ss) = reach().await else { return Ok(None) };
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

/// The kind and id of every entry, and no value: the keyring is not unlocked for it. `None` when no keyring answers.
pub async fn names() -> anyhow::Result<Option<Vec<(String, String)>>> {
    let Some(ss) = connect().await else { return Ok(None) };
    let col = ss.get_default_collection().await?;
    let mut out = Vec::new();
    for item in col.search_items(HashMap::from([("app", APP)])).await? {
        let mut a = item.get_attributes().await?;
        if let (Some(kind), Some(id)) = (a.remove("kind"), a.remove("id")) {
            out.push((kind, id));
        }
    }
    out.sort();
    Ok(Some(out))
}

/// What the keyring has under the name of `k` now.
pub async fn now(k: &Kept) -> anyhow::Result<Option<String>> {
    let ss = reach().await.ok_or_else(|| anyhow::anyhow!("no keyring answers"))?;
    get(&ss, attrs(k)).await
}

/// One step: the keyring replaces the entry of the same name (`put` creates with `replace`). Never "delete, then create": a stop, a
/// limit or an error between the two would lose the old value and the new one.
pub async fn keep(k: &Kept) -> anyhow::Result<()> {
    let ss = reach().await.ok_or_else(|| anyhow::anyhow!("no keyring answers"))?;
    put(&ss, &k.label, attrs(k), &k.value).await
}

/// Remove the entry under the name of `k`; it is no error when there is none.
pub async fn forget(k: &Kept) -> anyhow::Result<()> {
    let ss = reach().await.ok_or_else(|| anyhow::anyhow!("no keyring answers"))?;
    delete(&ss, attrs(k)).await
}

/// Whether a keyring answers now.
pub async fn answers() -> bool {
    reach().await.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `keep` replaces in one step; nothing in it deletes first.
    #[test]
    fn keeping_a_value_never_deletes_the_old_one_first() {
        let code = include_str!("all.rs").split("#[cfg(test)]").next().unwrap();
        let keep = code.split("pub async fn keep(").nth(1).unwrap().split("\n}\n").next().unwrap();
        assert!(keep.contains("put(&ss") && !keep.contains("delete("), "{keep}");
        let put = include_str!("../secrets.rs").split("async fn put<").nth(1).unwrap().split("\n}\n").next().unwrap();
        assert!(put.contains("create_item(label, attrs, key.as_bytes(), true,"), "the keyring is told to replace: {put}");
    }

    #[test]
    fn an_instance_with_a_home_of_its_own_uses_no_keyring_unless_it_is_asked_to() {
        assert_eq!([uses(false, false), uses(false, true), uses(true, true), uses(true, false)], [true, true, true, false]);
    }

    /// Every function here goes through `reach`: one that connected by itself would search the keyring of the login from a test's
    /// daemon, as `now` and `forget` did.
    #[test]
    fn nothing_in_this_file_connects_to_the_keyring_but_the_one_way_that_checks_first() {
        let source = include_str!("all.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        assert_eq!(code.matches("connect()").count(), 1, "one call, in `reach`");
        let way = code.split("async fn reach()").nth(1).unwrap().split("\n}\n").next().unwrap();
        assert!(way.contains("if uses_keyring()") && way.contains("connect().await"));
        assert!(!code.contains("SecretService::connect"));
    }

    /// The whole daemon: only two files open the keyring themselves, and each of their stores is the file, not the keyring, under
    /// `KAGENT_HOME` (chosen when the store is made). A new file that connects by itself fails here.
    #[test]
    fn no_other_file_of_the_daemon_opens_the_keyring_by_itself() {
        fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs") && std::fs::read_to_string(&path).unwrap().contains(concat!("SecretService::", "connect")) {
                    found.push(path.to_string_lossy().to_string());
                }
            }
        }
        let mut found = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        found.sort();
        // This file names the call only in its tests.
        let known = ["src/secrets.rs", "src/secrets/all.rs", "src/web/settings.rs"];
        assert!(found.len() == known.len() && found.iter().zip(known).all(|(f, k)| f.ends_with(k)), "go through secrets::all: {found:?}");
        // Each of the two chooses the file under a home of its own, at every place it makes a store.
        let own_home = r#"std::env::var_os("KAGENT_HOME").is_some() && std::env::var_os("KAGENT_KEYRING").is_none()"#;
        assert_eq!(include_str!("../secrets.rs").matches(own_home).count(), 3);
        let settings = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("web").join("settings.rs");
        assert_eq!(std::fs::read_to_string(settings).unwrap().matches(own_home).count(), 1);
    }
}
