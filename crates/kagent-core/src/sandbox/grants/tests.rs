//! The grants a sandboxed check may read (workflows.md section 23.4): every rule of the deny list, a parent and a child of each entry,
//! symlinks resolved before granting, and a grant that moved refused. A fake home folder in a temporary folder, never the real one.

use super::*;

struct Fake {
    _dir: tempfile::TempDir,
    home: PathBuf,
    project: PathBuf,
    f: Forbidden,
}

fn fake() -> Fake {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap().join("home/me");
    for d in [".ssh", ".gnupg", ".config/kagent", ".config/BraveSoftware", ".local/share/kagent", ".local/share/keyrings", ".cargo/bin", ".rustup/toolchains", ".nvm", "code/proj/.git", "code/other", ".cache/tool"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    std::fs::write(home.join(".cargo/credentials.toml"), "token").unwrap();
    std::fs::write(home.join(".cargo/env"), "x").unwrap();
    let project = home.join("code/proj");
    let f = Forbidden::new(&home, &[home.join(".config/kagent"), home.join(".local/share/kagent")]);
    Fake { _dir: dir, home, project, f }
}

#[test]
fn a_toolchain_folder_is_granted_by_its_canonical_path() {
    let x = fake();
    for g in ["~/.cargo", "~/.rustup", "~/.nvm", "~/.cache/tool", "/usr/lib", "~/code/other"] {
        let typed = if g.starts_with('~') { g.to_string() } else { g.to_string() };
        let real = check_grant(&typed, Some(&x.project), &x.f).unwrap_or_else(|e| panic!("{g}: {e}"));
        assert!(real.is_absolute() && real.is_dir(), "{g}");
    }
    assert_eq!(check_grant("~/.cargo", Some(&x.project), &x.f).unwrap(), x.home.join(".cargo"));
    // A symlink is resolved before it is granted: what is stored is the real folder.
    std::os::unix::fs::symlink(x.home.join(".rustup"), x.home.join("rust-link")).unwrap();
    assert_eq!(check_grant("~/rust-link", Some(&x.project), &x.f).unwrap(), x.home.join(".rustup"));
}

#[test]
fn the_deny_list_its_parents_and_its_children_are_never_granted() {
    let x = fake();
    let refused = |g: &str| check_grant(g, Some(&x.project), &x.f).unwrap_err();
    let uid_run = format!("/run/user/{}", uid());
    for g in ["/", "~", "~/", "~/.ssh", "~/.gnupg", "~/.config", "~/.config/kagent", "~/.config/BraveSoftware", "~/.local/share/kagent", "~/.local/share/keyrings", "~/.local/share", "~/.local", "/run", uid_run.as_str(), "/proc", "/sys", "/dev", "/tmp", "/tmp/.X11-unix"] {
        let e = refused(g);
        assert!(e.contains("never") || e.contains("does not exist"), "{g}: {e}");
    }
    // The parent of the home folder is refused (it holds it), and so is a child of a denied folder.
    let parent = x.home.parent().unwrap().to_string_lossy().to_string();
    assert!(refused(&parent).contains("home folder"));
    std::fs::create_dir_all(x.home.join(".ssh/keys")).unwrap();
    assert!(refused("~/.ssh/keys").contains(".ssh"));
    // A symlink that leads into the deny list is refused by where it leads.
    std::os::unix::fs::symlink(x.home.join(".ssh"), x.home.join("innocent")).unwrap();
    assert!(refused("~/innocent").contains(".ssh"));
}

#[test]
fn the_project_is_never_a_grant_nor_a_folder_in_it_nor_a_parent_of_it() {
    let x = fake();
    std::fs::create_dir_all(x.project.join("vendor")).unwrap();
    for g in ["~/code/proj", "~/code/proj/vendor", "~/code/proj/.git", "~/code"] {
        let e = check_grant(g, Some(&x.project), &x.f).unwrap_err();
        assert!(e.contains("project"), "{g}: {e}");
    }
    // A symlink outside the project that leads into it is refused too.
    std::os::unix::fs::symlink(x.project.join("vendor"), x.home.join("vend")).unwrap();
    assert!(check_grant("~/vend", Some(&x.project), &x.f).unwrap_err().contains("project"));
}

#[test]
fn a_grant_must_be_typed_absolute_existing_and_a_folder() {
    let x = fake();
    assert!(check_grant("relative/dir", None, &x.f).unwrap_err().contains("absolute"));
    assert!(check_grant("", None, &x.f).is_err());
    assert!(check_grant("~/nope", None, &x.f).unwrap_err().contains("does not exist"));
    assert!(check_grant("~/.cargo/env", None, &x.f).unwrap_err().contains("not a folder"));
    assert!(check_grant("/usr/lib\n", None, &x.f).is_ok(), "surrounding space is trimmed");
    assert!(check_grant("/usr/l\u{7}ib", None, &x.f).is_err());
}

#[test]
fn a_grant_that_moved_is_refused_before_a_check_and_never_followed() {
    let x = fake();
    let stored = check_grant("~/.nvm", Some(&x.project), &x.f).unwrap();
    assert_eq!(recheck(&stored, Some(&x.project), &x.f).unwrap(), stored);
    // Someone replaces the folder by a symlink to a secret: the grant is not mounted.
    std::fs::remove_dir_all(&stored).unwrap();
    std::os::unix::fs::symlink(x.home.join(".ssh"), &stored).unwrap();
    let e = recheck(&stored, Some(&x.project), &x.f).unwrap_err();
    assert!(e.contains(".ssh"), "{e}");
    // Or by a symlink to another allowed folder: still refused, it moved.
    std::fs::remove_file(&stored).unwrap();
    std::os::unix::fs::symlink(x.home.join(".cache/tool"), &stored).unwrap();
    assert!(recheck(&stored, Some(&x.project), &x.f).unwrap_err().contains("moved"));
}

#[test]
fn credential_files_inside_a_grant_are_masked() {
    let x = fake();
    let cargo = x.home.join(".cargo");
    let m = masks(&cargo, &x.f);
    assert_eq!(m, vec![(cargo.join("credentials.toml"), false)]);
    std::fs::write(x.home.join(".cache/tool/.npmrc"), "//registry/:_authToken=x").unwrap();
    assert_eq!(masks(&x.home.join(".cache/tool"), &x.f), vec![(x.home.join(".cache/tool/.npmrc"), false)]);
    assert!(masks(&x.home.join(".nvm"), &x.f).is_empty());
}
