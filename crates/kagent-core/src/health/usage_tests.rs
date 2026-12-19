use super::*;
use std::collections::HashMap;
use std::os::unix::fs::symlink;

fn put(p: &Path, kb: usize) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, vec![7u8; kb * 1024]).unwrap();
}

/// A probe that says some paths are on another device or belong to another user.
#[derive(Default)]
struct Fake {
    dev: HashMap<&'static str, u64>,
    uid: HashMap<&'static str, u32>,
}
impl Probe for Fake {
    fn dev(&self, p: &Path, m: &Metadata) -> u64 {
        self.dev.iter().find(|(k, _)| p.ends_with(k)).map_or(m.dev(), |(_, d)| *d)
    }
    fn uid(&self, p: &Path, m: &Metadata) -> u32 {
        self.uid.iter().find(|(k, _)| p.ends_with(k)).map_or(m.uid(), |(_, u)| *u)
    }
}

fn run(root: &Path, opts: &Options, probe: &dyn Probe) -> Usage {
    scan(root, opts, probe, &Progress::default()).unwrap()
}

fn find<'a>(n: &'a Node, name: &str) -> Option<&'a Node> {
    n.children.iter().find(|c| c.name == name)
}

#[test]
fn sizes_the_tree_and_the_lists_of_a_small_home() {
    let d = tempfile::tempdir().unwrap();
    put(&d.path().join("big/a.bin"), 2048);
    put(&d.path().join("big/deep/b.bin"), 1024);
    put(&d.path().join("small/c.txt"), 8);
    put(&d.path().join("loose.dat"), 64);
    let u = run(d.path(), &Options::new(2), &RealProbe);
    assert!(!u.partial && u.unreadable == 0 && u.skipped_count == 0);
    let big = find(&u.tree, "big").unwrap();
    assert!(big.bytes >= 3 << 20 && big.bytes < 3 * (1 << 20) + 65536, "{}", big.bytes);
    assert_eq!(big.children.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a.bin", "deep"], "children by size");
    assert!(u.tree.bytes >= big.bytes + 64 * 1024, "the root holds everything");
    assert_eq!(u.top_dirs[0].path, d.path().join("big").display().to_string(), "the largest folder first");
    assert_eq!(u.top_dirs.iter().map(|i| i.path.rsplit('/').next().unwrap()).collect::<Vec<_>>(), ["big", "deep", "small"], "folders at any depth");
    assert_eq!(u.top_files[0].path, d.path().join("big/a.bin").display().to_string());
    assert!(u.top_files.windows(2).all(|w| w[0].bytes >= w[1].bytes));
    // depth 1: the children of the root only, but the sizes still include everything below.
    let one = run(d.path(), &Options::new(1), &RealProbe);
    assert!(find(&one.tree, "big").unwrap().children.is_empty());
    assert_eq!(find(&one.tree, "big").unwrap().bytes, big.bytes);
}

#[test]
fn a_symlink_loop_and_a_link_out_are_never_followed() {
    let d = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    put(&outside.path().join("huge.bin"), 8192);
    put(&d.path().join("a/f.bin"), 16);
    symlink(d.path(), d.path().join("a/loop")).unwrap();
    symlink(outside.path(), d.path().join("a/out")).unwrap();
    symlink(outside.path().join("huge.bin"), d.path().join("a/file-link")).unwrap();
    let u = run(d.path(), &Options::new(3), &RealProbe);
    assert!(u.tree.bytes < 1 << 20, "{}: the 8 MB behind the links is not counted", u.tree.bytes);
    assert!(u.top_files.iter().all(|f| !f.path.contains("huge")), "a link is not a file of the list");
    assert!(u.entries <= 8, "the loop did not multiply the walk: {}", u.entries);
}

#[test]
fn another_file_system_another_user_and_a_virtual_mount_are_skipped_and_named() {
    let d = tempfile::tempdir().unwrap();
    put(&d.path().join("mnt/disk2/data.bin"), 4096);
    put(&d.path().join("others/secret.bin"), 512);
    put(&d.path().join("run/user/x"), 512);
    put(&d.path().join("mine/ok.bin"), 32);
    let probe = Fake { dev: HashMap::from([("mnt", 4242)]), uid: HashMap::from([("others", 0)]) };
    let mut o = Options::new(2);
    o.only_uid = Some(std::fs::metadata(d.path()).unwrap().uid());
    o.virtual_mounts = vec![d.path().join("run")];
    let u = run(d.path(), &o, &probe);
    let reasons: Vec<(&str, &str)> = u.skipped.iter().map(|s| (s.path.rsplit('/').next().unwrap(), s.reason)).collect();
    for want in [("mnt", "another file system"), ("others", "another user's"), ("run", "a virtual file system")] {
        assert!(reasons.contains(&want), "{want:?} in {reasons:?}");
    }
    assert_eq!(u.skipped_count, 3);
    assert!(find(&u.tree, "mine").is_some() && find(&u.tree, "mnt").is_none() && find(&u.tree, "others").is_none());
    assert!(u.tree.bytes < 1 << 20, "none of the skipped bytes is counted: {}", u.tree.bytes);
}

#[test]
fn an_unreadable_folder_is_counted_and_the_scan_goes_on() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    put(&d.path().join("locked/x.bin"), 64);
    put(&d.path().join("open/y.bin"), 64);
    std::fs::set_permissions(d.path().join("locked"), std::fs::Permissions::from_mode(0o000)).unwrap();
    let u = run(d.path(), &Options::new(2), &RealProbe);
    std::fs::set_permissions(d.path().join("locked"), std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    if std::fs::metadata("/proc/self").unwrap().uid() != 0 {
        assert_eq!(u.unreadable, 1);
        assert!(find(&u.tree, "locked").is_some_and(|n| n.bytes < 64 * 1024), "the folder itself, not what is inside");
    }
    assert!(find(&u.tree, "open").unwrap().bytes >= 64 * 1024);
}

#[test]
fn a_huge_sparse_file_counts_for_the_blocks_it_uses() {
    let d = tempfile::tempdir().unwrap();
    let f = std::fs::File::create(d.path().join("sparse.img")).unwrap();
    if f.set_len(1 << 40).is_err() {
        return; // a file system without sparse files of a terabyte: nothing to test here
    }
    put(&d.path().join("real.bin"), 256);
    let u = run(d.path(), &Options::new(1), &RealProbe);
    assert!(u.tree.bytes < 4 << 20, "a terabyte of nothing is {} bytes", u.tree.bytes);
    assert!(u.top_files[0].path.ends_with("real.bin") || u.top_files[0].bytes < 4 << 20);
}

#[test]
fn the_time_limit_and_cancel_give_a_partial_result() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..10 {
        put(&d.path().join(format!("d{i}/f")), 4);
    }
    let mut o = Options::new(2);
    o.limit = Duration::ZERO;
    assert!(run(d.path(), &o, &RealProbe).partial, "no time: partial");
    let p = Progress::default();
    p.cancel.store(true, Ordering::Relaxed);
    assert!(scan(d.path(), &Options::new(2), &RealProbe, &p).unwrap().partial, "cancelled: partial");
    let done = Progress::default();
    let u = scan(d.path(), &Options::new(2), &RealProbe, &done).unwrap();
    assert!(!u.partial);
    assert_eq!(done.entries.load(Ordering::Relaxed), u.entries, "the progress counted the same entries");
    assert!(done.bytes.load(Ordering::Relaxed) > 0 && !done.current.lock().unwrap().is_empty());
}

#[test]
fn many_children_are_cut_to_the_largest_and_one_other_row() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..30 {
        put(&d.path().join(format!("f{i:02}")), if i == 7 { 512 } else { 4 });
    }
    let mut o = Options::new(1);
    o.max_children = 5;
    let u = run(d.path(), &o, &RealProbe);
    assert_eq!(u.tree.children.len(), 6);
    assert_eq!(u.tree.children[0].name, "f07");
    assert!(u.tree.children[5].name.starts_with("(other: 25 items)"));
    assert!(u.tree.children.iter().map(|c| c.bytes).sum::<u64>() <= u.tree.bytes);
}

#[test]
fn the_root_is_the_home_or_below_it_only() {
    let home = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("work/x")).unwrap();
    symlink(other.path(), home.path().join("escape")).unwrap();
    std::fs::write(home.path().join("file"), "x").unwrap();
    let home_c = home.path().canonicalize().unwrap();
    assert_eq!(resolve_root(None, home.path()).unwrap(), home_c);
    assert_eq!(resolve_root(Some(home.path().join("work").to_str().unwrap()), home.path()).unwrap(), home_c.join("work"));
    for bad in [other.path().to_str().unwrap().to_string(), home.path().join("escape").display().to_string(), "/".into(), home.path().join("work/../../etc").display().to_string(), home.path().join("file").display().to_string()] {
        assert!(resolve_root(Some(&bad), home.path()).is_err(), "{bad} must be refused");
    }
}

#[test]
fn virtual_mounts_come_from_the_mount_table() {
    let text = "proc /proc proc rw 0 0\n/dev/nvme0n1p2 / ext4 rw 0 0\ntmpfs /run tmpfs rw 0 0\ncgroup2 /sys/fs/cgroup cgroup2 rw 0 0\ngvfsd-fuse /run/user/1000/gvfs fuse.gvfsd-fuse rw 0 0\nsshfs /home/me/My\\040Server fuse.sshfs rw 0 0\n";
    assert_eq!(virtual_mounts(text), [PathBuf::from("/proc"), PathBuf::from("/sys/fs/cgroup"), PathBuf::from("/run/user/1000/gvfs")]);
}
