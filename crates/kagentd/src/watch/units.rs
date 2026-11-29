//! Failed systemd units through one kept D-Bus connection per bus instead of `systemctl --failed` twice a minute
//! (docs/specs/footprint.md section 4, R3). `ListUnitsFiltered(["failed"])` of the manager of the system and of the user.

use zbus::OwnedObjectPath;
use zbus::Connection;

/// One row of `ListUnitsFiltered`: name, description, load, active, sub, followed, unit path, job id, job type, job path.
pub type Row = (String, String, String, String, String, String, OwnedObjectPath, u32, String, OwnedObjectPath);

/// The names of the failed units of the rows (what `rules::failed_units` reads from `systemctl --output=json`).
pub fn failed_names(rows: &[Row]) -> Vec<String> {
    rows.iter().filter(|r| r.3 == "failed").map(|r| r.0.clone()).collect()
}

/// The two buses, connected when first asked and kept; a call that fails drops its connection (the next asks again).
#[derive(Default)]
pub struct FailedUnits {
    system: Option<Connection>,
    user: Option<Connection>,
}

impl FailedUnits {
    /// `None`: the bus or the manager did not answer (the caller falls back to `systemctl`).
    pub async fn list(&mut self, user: bool) -> Option<Vec<String>> {
        let slot = if user { &mut self.user } else { &mut self.system };
        if slot.is_none() {
            *slot = if user { Connection::session().await } else { Connection::system().await }.ok();
        }
        let conn = slot.clone()?;
        let reply = conn.call_method(Some("org.freedesktop.systemd1"), "/org/freedesktop/systemd1", Some("org.freedesktop.systemd1.Manager"), "ListUnitsFiltered", &(vec!["failed"],)).await;
        let rows = reply.ok().and_then(|m| m.body().deserialize::<Vec<Row>>().ok());
        if rows.is_none() {
            *slot = None;
        }
        rows.map(|r| failed_names(&r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::rules::failed_units;

    fn row(name: &str, active: &str) -> Row {
        (name.into(), "d".into(), "loaded".into(), active.into(), "failed".into(), String::new(), OwnedObjectPath::try_from("/org/freedesktop/systemd1/unit/x").unwrap(), 0, String::new(), OwnedObjectPath::try_from("/").unwrap())
    }

    // `systemctl --user --failed --output=json` on a Kubuntu desktop (recorded) and the rows the manager gave for the same state.
    const JSON: &str = r#"[{"unit":"app-\\x2fusr\\x2fshare\\x2fkubuntu\\x2dnotification\\x2dhelper\\x2fwhoopsie\\x2dupload\\x2dall@b064.service","load":"loaded","active":"failed","sub":"failed","description":"/usr/share/kubuntu-notification-helper/whoopsie-upload-all"},{"unit":"foo.service","load":"loaded","active":"failed","sub":"failed","description":"Foo"}]"#;

    #[test]
    fn the_rows_name_the_same_units_as_systemctl() {
        let rows = vec![row(r"app-\x2fusr\x2fshare\x2fkubuntu\x2dnotification\x2dhelper\x2fwhoopsie\x2dupload\x2dall@b064.service", "failed"), row("foo.service", "failed"), row("ok.service", "active")];
        let mut new = failed_names(&rows);
        let mut old = failed_units(JSON);
        new.sort();
        old.sort();
        assert_eq!(new, old);
        assert_eq!(new.len(), 2, "an active unit is not failed");
        assert!(failed_names(&[]).is_empty() && failed_units("[]").is_empty());
    }
}
