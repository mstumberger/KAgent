//! Who else could change a file: the "nobody else can write" rule shared by programs (`local-models.md` section 13.1) and model files
//! (`models-folder.md` section 6). A file or folder is safe when it belongs to the owner's user or root and neither other users nor a
//! group can write it, except the owner's own PRIVATE group (no other member, nobody else's primary group). Pure over metadata and over
//! the text of `/etc/passwd` and `/etc/group`, so tests feed it made-up values.

use std::path::Path;

/// What decides whether a file or folder can be changed by someone else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meta {
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
}

impl Meta {
    pub fn of(m: &std::fs::Metadata) -> Meta {
        use std::os::unix::fs::MetadataExt;
        Meta { uid: m.uid(), gid: m.gid(), mode: m.mode() }
    }
}

/// The daemon's user: its uid, and its primary group when that group is its own (no other member).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Owner {
    pub uid: u32,
    pub private_gid: Option<u32>,
}

/// `uid`'s primary group from `passwd`, when it is private: the group database lists no member of it but the user, and no other user
/// has it as primary group.
pub fn private_gid(uid: u32, passwd: &str, group: &str) -> Option<u32> {
    let users: Vec<(String, u32, u32)> = passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() >= 4).then(|| Some((f[0].to_string(), f[2].parse().ok()?, f[3].parse().ok()?))).flatten()
        })
        .collect();
    let (name, _, gid) = users.iter().find(|(_, u, _)| *u == uid)?.clone();
    if users.iter().any(|(_, u, g)| *g == gid && *u != uid) {
        return None;
    }
    let line = group.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() >= 4 && f[2].parse::<u32>().ok() == Some(gid))?;
    line[3].split(',').map(str::trim).filter(|m| !m.is_empty()).all(|m| m == name).then_some(gid)
}

/// The user name of `uid` in `passwd`.
pub fn user_name(uid: u32, passwd: &str) -> Option<String> {
    passwd.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() >= 3 && f[2].parse::<u32>().ok() == Some(uid)).map(|f| f[0].to_string())
}

impl Owner {
    /// The user this process runs as, from `/etc/passwd` and `/etc/group`. Unreadable: no group is private.
    pub fn of_this_process() -> Owner {
        let uid = crate::sandbox::grants::uid();
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        Owner { uid, private_gid: private_gid(uid, &read("/etc/passwd"), &read("/etc/group")) }
    }
}

/// Why `path` (with `m`) could be changed by someone other than the owner, root or the owner's private group, with the command that
/// fixes it; `None` when nobody else can.
pub fn writable_problem(path: &Path, m: Meta, owner: &Owner) -> Option<String> {
    let shown = path.display();
    if m.uid != owner.uid && m.uid != 0 {
        return Some(format!("{shown} belongs to another user (uid {})", m.uid));
    }
    let others = m.mode & 0o002 != 0;
    let group = m.mode & 0o020 != 0 && Some(m.gid) != owner.private_gid;
    match (group, others) {
        (true, true) => Some(format!("{shown} can be written by its group and by other users; run: chmod go-w '{shown}'")),
        (true, false) => Some(format!("{shown} can be written by its group (gid {}); run: chmod g-w '{shown}'", m.gid)),
        (false, true) => Some(format!("{shown} can be written by other users; run: chmod o-w '{shown}'")),
        (false, false) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_root_and_a_private_group_may_write_nobody_else() {
        let me = Owner { uid: 1000, private_gid: Some(1000) };
        let p = Path::new("/m");
        assert_eq!(writable_problem(p, Meta { uid: 1000, gid: 1000, mode: 0o40775 }, &me), None, "the private group");
        assert_eq!(writable_problem(p, Meta { uid: 0, gid: 0, mode: 0o40755 }, &me), None, "root");
        assert!(writable_problem(p, Meta { uid: 1000, gid: 100, mode: 0o40775 }, &me).unwrap().contains("chmod g-w '/m'"));
        assert!(writable_problem(p, Meta { uid: 1000, gid: 1000, mode: 0o40777 }, &me).unwrap().contains("chmod o-w '/m'"));
        assert!(writable_problem(p, Meta { uid: 1000, gid: 100, mode: 0o40777 }, &me).unwrap().contains("chmod go-w"));
        assert!(writable_problem(p, Meta { uid: 1001, gid: 1000, mode: 0o40700 }, &me).unwrap().contains("another user"));
        let shared = Owner { uid: 1000, private_gid: None };
        assert!(writable_problem(p, Meta { uid: 1000, gid: 1000, mode: 0o40775 }, &shared).is_some(), "a group that is not private");
    }

    #[test]
    fn the_user_name_comes_from_passwd() {
        let passwd = "root:x:0:0::/root:/bin/sh\nme:x:1000:1000::/home/me:/bin/sh\n";
        assert_eq!(user_name(1000, passwd).as_deref(), Some("me"));
        assert_eq!(user_name(7, passwd), None);
    }
}
