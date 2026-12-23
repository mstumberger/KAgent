use super::*;
use kagent_core::fsperm::private_gid;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;

const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\nme:x:1000:1000:Me:/home/me:/bin/bash\nother:x:1001:1001::/home/other:/bin/sh\n";

#[test]
fn the_owners_group_is_private_only_when_nobody_else_is_in_it() {
    let group = "root:x:0:\nme:x:1000:\nother:x:1001:\nstaff:x:50:me,other\n";
    assert_eq!(private_gid(1000, PASSWD, group), Some(1000));
    assert_eq!(private_gid(1000, PASSWD, "me:x:1000:me\n"), Some(1000), "the user itself listed");
    assert_eq!(private_gid(1000, PASSWD, "me:x:1000:other\n"), None, "another member");
    let shared = format!("{PASSWD}guest:x:1002:1000::/home/guest:/bin/sh\n");
    assert_eq!(private_gid(1000, &shared, group), None, "another user has it as primary group");
    assert_eq!(private_gid(1000, PASSWD, "staff:x:50:\n"), None, "no line for the group");
    assert_eq!(private_gid(4242, PASSWD, group), None, "an unknown user");
    assert_eq!(private_gid(1000, "", ""), None);
}

/// A made-up file system: path to (uid, gid, mode).
fn tree(entries: &[(&str, u32, u32, u32)]) -> impl Fn(&Path) -> Option<Meta> {
    let map: BTreeMap<PathBuf, Meta> = entries.iter().map(|(p, uid, gid, mode)| (PathBuf::from(p), Meta { uid: *uid, gid: *gid, mode: *mode })).collect();
    move |p: &Path| map.get(p).copied()
}

#[test]
fn every_folder_above_the_binary_is_checked_and_the_refusal_names_the_path_and_the_fix() {
    let owner = Owner { uid: 1000, private_gid: Some(1000) };
    let base = [("/", 0, 0, 0o40755), ("/home", 0, 0, 0o40755), ("/home/me", 1000, 1000, 0o40750)];
    let real = Path::new("/home/me/llama.cpp/build/bin/llama-server");
    let paths = chain(real.parent().unwrap(), real, None);
    assert_eq!(paths.len(), 7, "the file and every folder up to /: {paths:?}");
    // The owner's umask 0002 under a private group: accepted.
    let mut t = base.to_vec();
    t.extend([("/home/me/llama.cpp", 1000, 1000, 0o40775), ("/home/me/llama.cpp/build", 1000, 1000, 0o40775), ("/home/me/llama.cpp/build/bin", 1000, 1000, 0o40775), ("/home/me/llama.cpp/build/bin/llama-server", 1000, 1000, 0o100775)]);
    assert_eq!(check(&paths, &owner, tree(&t)), Ok(()));
    // A folder two levels up writable by a shared group: refused, naming that folder and the command.
    t[4] = ("/home/me/llama.cpp/build", 1000, 50, 0o40775);
    assert_eq!(check(&paths, &owner, tree(&t)), Err("/home/me/llama.cpp/build can be written by its group (gid 50); run: chmod g-w '/home/me/llama.cpp/build'".into()));
    // Without a private group the owner's own group counts as a group.
    t[4] = ("/home/me/llama.cpp/build", 1000, 1000, 0o40775);
    let shared = Owner { uid: 1000, private_gid: None };
    assert!(check(&paths, &shared, tree(&t)).unwrap_err().starts_with("/home/me/llama.cpp/build/bin/llama-server can be written by its group"));
    // Others can write (a sticky /tmp too): refused.
    let tmp = Path::new("/tmp/x/llama-server");
    let t2 = [("/", 0, 0, 0o40755), ("/tmp", 0, 0, 0o41777), ("/tmp/x", 1000, 1000, 0o40755), ("/tmp/x/llama-server", 1000, 1000, 0o100755)];
    assert_eq!(check(&chain(tmp.parent().unwrap(), tmp, None), &owner, tree(&t2)), Err("/tmp can be written by its group and by other users; run: chmod go-w '/tmp'".into()));
    let srv = Path::new("/srv/llama-server");
    let t4 = [("/", 0, 0, 0o40755), ("/srv", 0, 0, 0o40757), ("/srv/llama-server", 0, 0, 0o100755)];
    assert_eq!(check(&chain(srv.parent().unwrap(), srv, None), &owner, tree(&t4)), Err("/srv can be written by other users; run: chmod o-w '/srv'".into()));
    let t3 = [("/", 0, 0, 0o40755), ("/opt", 0, 50, 0o40777), ("/opt/llama-server", 0, 0, 0o100755)];
    let opt = Path::new("/opt/llama-server");
    assert_eq!(check(&chain(opt.parent().unwrap(), opt, None), &owner, tree(&t3)), Err("/opt can be written by its group and by other users; run: chmod go-w '/opt'".into()));
    // Another user's folder, and a folder that cannot be read.
    t[3] = ("/home/me/llama.cpp", 1001, 1001, 0o40755);
    assert_eq!(check(&paths, &owner, tree(&t)), Err("/home/me/llama.cpp belongs to another user (uid 1001)".into()));
    assert!(check(&paths, &owner, tree(&base)).unwrap_err().ends_with("cannot be read"));
}

#[test]
fn a_link_is_checked_at_its_target_and_at_its_own_folder() {
    let paths = chain(Path::new("/home/me/bin"), Path::new("/opt/llama/llama-server"), None);
    for p in ["/opt/llama/llama-server", "/opt/llama", "/opt", "/", "/home/me/bin", "/home/me", "/home"] {
        assert!(paths.contains(&PathBuf::from(p)), "{p}: {paths:?}");
    }
    assert_eq!(paths.iter().filter(|p| p.as_path() == Path::new("/")).count(), 1);
    // The walk of a test stops at its temporary folder.
    assert_eq!(chain(Path::new("/t/a"), Path::new("/t/a/x"), Some(Path::new("/t"))), vec![PathBuf::from("/t/a/x"), PathBuf::from("/t/a"), PathBuf::from("/t")]);
}

fn bin_in(dir: &Path, name: &str) -> PathBuf {
    let b = dir.join(name);
    kagent_core::testkit::write_program(&b, "#!/bin/sh\nexit 0\n");
    b
}

fn dir(p: &Path, mode: u32) {
    std::fs::create_dir_all(p).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap(); // not a program
}

#[test]
fn on_disk_the_program_is_found_in_absolute_path_entries_resolved_and_refused_with_the_path_that_is_open() {
    let owner = Owner { uid: kagent_core::sandbox::grants::uid(), private_gid: None };
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    dir(root, 0o700);
    let good = root.join("a/good");
    dir(&root.join("a"), 0o755);
    dir(&good, 0o755);
    let b = bin_in(&good, "llama-server");
    let real = std::fs::canonicalize(&b).unwrap();
    let links = root.join("links");
    dir(&links, 0o755);
    std::os::unix::fs::symlink(&b, links.join("llama-server")).unwrap();
    let on_path = || Some(std::env::join_paths([links.clone()]).unwrap());
    assert_eq!(find_binary("llama-server", None, true, on_path(), &owner, Some(root)), Binary::Found(real.clone()));
    let rel = std::env::join_paths([PathBuf::from("relative/bin"), PathBuf::from(".")]).unwrap();
    assert_eq!(find_binary("llama-server", None, true, Some(rel), &owner, Some(root)), Binary::Missing, "relative entries are never searched");
    assert_eq!(find_binary("llama-server", None, false, on_path(), &owner, Some(root)), Binary::Missing);
    // A folder ABOVE the binary's folder open to everyone: refused, naming it.
    dir(&root.join("a"), 0o757);
    let Binary::Refused { path, why } = find_binary("llama-server", None, true, on_path(), &owner, Some(root)) else { panic!("refused") };
    assert_eq!(path, links.join("llama-server"));
    let a = std::fs::canonicalize(root.join("a")).unwrap();
    assert!(why.contains(&format!("{} can be written by other users; run: chmod o-w '{}'", a.display(), a.display())), "{why}");
    dir(&root.join("a"), 0o755);
    // The link's own folder open: someone could replace the link.
    dir(&links, 0o775);
    let Binary::Refused { why, .. } = find_binary("llama-server", None, true, on_path(), &owner, Some(root)) else { panic!("refused") };
    assert!(why.contains("links can be written by its group") && why.contains("chmod g-w"), "{why}");
    dir(&links, 0o755);
    // The same lookup for the wrapper.
    let sr = bin_in(&good, "systemd-run");
    let path_good = || Some(std::env::join_paths([PathBuf::from("."), good.clone()]).unwrap());
    assert_eq!(find_binary("systemd-run", None, true, path_good(), &owner, Some(root)), Binary::Found(std::fs::canonicalize(&sr).unwrap()));
    dir(&good, 0o777);
    assert!(matches!(find_binary("systemd-run", None, true, path_good(), &owner, Some(root)), Binary::Refused { .. }));
    dir(&good, 0o755);
    let other = Owner { uid: owner.uid.wrapping_add(1), private_gid: None };
    let Binary::Refused { why, .. } = find_binary("llama-server", Some(&b), false, None, &other, Some(root)) else { panic!("refused") };
    assert!(why.contains("belongs to another user"), "{why}");
    assert_eq!(find_binary("llama-server", Some(&b), false, None, &owner, Some(root)), Binary::Found(real));
}

#[test]
fn no_program_on_the_routers_start_path_comes_from_an_unchecked_lookup() {
    // The router's own files: llama-server and systemd-run come only through `find_binary`, never `xdg::which` (which takes relative
    // PATH entries and checks no owner).
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/local_models");
    let mut seen = 0;
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with("router") || name.contains("tests") || !name.ends_with(".rs") {
            continue;
        }
        let text = std::fs::read_to_string(e.path()).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap_or("");
        assert!(!code.contains("xdg::which("), "{name} finds a program without the trusted lookup");
        seen += 1;
    }
    assert!(seen >= 6, "the router's files were read: {seen}");
}
