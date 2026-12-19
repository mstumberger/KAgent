//! Installs in a shell line (tools.md section 5, #309; security work): which programs of the line install software, and which
//! packages they name. Read on the parsed programs of `safety::programs` (pipes, chains, `bash -c` bodies, past `sudo`, `env` and
//! `timeout` prefixes), never on the raw text. Every package manager is recognised whatever this machine uses (`super::PackageManager`
//! names the one it has): a `dnf install` on Ubuntu is still an attempt to install. An install asks in every mode and is never
//! allow-listable (allow-list.md class J). The words of the line are data: they are only matched, never run.

use crate::safety::{programs, Program};

/// What an install line names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    /// The program, as its base name (`apt-get`, `flatpak`, `pip3`).
    pub manager: String,
    /// The non-option words after the install verb (a flatpak remote is one of them).
    pub packages: Vec<String>,
}

/// At most this many packages are named on the card, each cut to `NAME_CHARS`.
const SHOWN: usize = 5;
const NAME_CHARS: usize = 60;

fn words(p: &Program) -> Vec<&str> {
    p.args.iter().map(String::as_str).collect()
}

fn is_option(w: &str) -> bool {
    w.starts_with('-') && w.len() > 1
}

/// The non-option words of `args`, with their positions.
fn plain<'a>(args: &[&'a str]) -> Vec<(usize, &'a str)> {
    args.iter().copied().enumerate().filter(|(_, w)| !is_option(w)).collect()
}

/// The packages after the verb at position `at`.
fn after(args: &[&str], at: usize) -> Vec<String> {
    args[at + 1..].iter().filter(|w| !is_option(w)).map(|w| w.to_string()).collect()
}

/// A subcommand verb (the first plain word) out of `verbs`: the packages after it.
fn verb(args: &[&str], verbs: &[&str]) -> Option<Vec<String>> {
    let (at, first) = *plain(args).first()?;
    verbs.contains(&first).then(|| after(args, at))
}

/// A short option cluster (`-Syu`) holding `letter`, or the long form.
fn short_has(w: &str, letter: char) -> bool {
    w.starts_with('-') && !w.starts_with("--") && w[1..].contains(letter)
}

/// pacman and its helpers: `-S` (not a query: `-Ss`, `-Si`, `-Sl`, `-Sg`, `-Sp`, `-Sc`) or `-U`, also `--sync`/`--upgrade`.
fn pacman(args: &[&str]) -> Option<Vec<String>> {
    let sync = args.iter().any(|w| (short_has(w, 'S') && !w[1..].chars().any(|c| "silgpc".contains(c))) || *w == "--sync");
    let file = args.iter().any(|w| short_has(w, 'U') || *w == "--upgrade");
    (sync || file).then(|| plain(args).into_iter().map(|(_, w)| w.to_string()).collect())
}

/// The install of one program of a line, or `None`.
fn install_of(p: &Program) -> Option<Install> {
    let mut name = p.name.as_str();
    let mut args = words(p);
    // `python3 -m pip install ...` is pip.
    if name.starts_with("python") && args.len() >= 2 && args[0] == "-m" && args[1].starts_with("pip") {
        name = "pip";
        args = args[2..].to_vec();
    }
    let has = |o: &str| args.iter().any(|w| *w == o || w.strip_prefix(o).is_some_and(|r| r.starts_with('=')));
    let packages = match name {
        "apt" | "apt-get" | "aptitude" => verb(&args, &["install", "reinstall"]),
        "dpkg" => (has("--install") || args.iter().any(|w| short_has(w, 'i'))).then(|| plain(&args).into_iter().map(|(_, w)| w.to_string()).collect()),
        "dnf" | "dnf5" | "yum" | "microdnf" => verb(&args, &["install", "reinstall", "localinstall", "groupinstall", "in"]).or_else(|| {
            let p = plain(&args);
            (p.first().map(|x| x.1) == Some("group") && p.get(1).map(|x| x.1) == Some("install")).then(|| after(&args, p[1].0))
        }),
        "zypper" => verb(&args, &["install", "in"]),
        "pacman" | "yay" | "paru" => pacman(&args),
        "flatpak" | "snap" | "pipx" => verb(&args, &["install"]),
        _ if name.starts_with("pip") && name[3..].chars().all(|c| c.is_ascii_digit() || c == '.') => {
            if has("--user") || has("--break-system-packages") {
                verb(&args, &["install"])
            } else {
                None
            }
        }
        "npm" | "pnpm" => (has("-g") || has("--global")).then(|| verb(&args, &["install", "i", "add"])).flatten(),
        "yarn" => {
            let p = plain(&args);
            (p.first().map(|x| x.1) == Some("global") && p.get(1).map(|x| x.1) == Some("add")).then(|| after(&args, p[1].0))
        }
        _ => None,
    }?;
    Some(Install { manager: name.to_string(), packages })
}

/// The installs of a command line, in the order they stand.
pub fn installs(cmd: &str) -> Vec<Install> {
    programs(cmd).iter().filter_map(install_of).collect()
}

/// The reason on the card of a line that installs software, naming the manager and the packages; `None` when it installs nothing.
pub fn install_reason(cmd: &str) -> Option<String> {
    let all = installs(cmd);
    let first = all.first()?;
    let names: Vec<String> = all.iter().flat_map(|i| i.packages.iter()).take(SHOWN).map(|p| crate::safety::shown(crate::util::truncate_str(p, NAME_CHARS), false)).collect();
    let count: usize = all.iter().map(|i| i.packages.len()).sum();
    let more = if count > SHOWN { format!(" and {} more", count - SHOWN) } else { String::new() };
    let what = if names.is_empty() { "no package named".to_string() } else { format!("{}{more}", names.join(", ")) };
    Some(format!("installs software ({}: {what}): asks every time", crate::safety::shown(&first.manager, false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner's session of 2026-12-19 and the other managers: every one is an install, its packages named.
    #[test]
    fn installs_of_every_manager_are_found_with_their_packages() {
        for (cmd, manager, pkgs) in [
            ("apt-get install -y carla 2>&1 | tail -5", "apt-get", vec!["carla"]),
            ("flatpak install flathub org.kde.carla 2>&1 | tail -5 || echo failed", "flatpak", vec!["flathub", "org.kde.carla"]),
            ("apt install htop", "apt", vec!["htop"]),
            ("sudo apt install -y htop vim", "apt", vec!["htop", "vim"]),
            ("cd /tmp && aptitude reinstall x", "aptitude", vec!["x"]),
            ("dpkg -i ./carla.deb", "dpkg", vec!["./carla.deb"]),
            ("dnf install -y carla", "dnf", vec!["carla"]),
            ("dnf group install 'Development Tools'", "dnf", vec!["Development Tools"]),
            ("yum localinstall a.rpm", "yum", vec!["a.rpm"]),
            ("zypper in carla", "zypper", vec!["carla"]),
            ("pacman -S carla", "pacman", vec!["carla"]),
            ("pacman -Syu", "pacman", vec![]),
            ("yay -S carla-git", "yay", vec!["carla-git"]),
            ("pacman -U ./x.pkg.tar.zst", "pacman", vec!["./x.pkg.tar.zst"]),
            ("snap install carla", "snap", vec!["carla"]),
            ("pipx install black", "pipx", vec!["black"]),
            ("pip install --user requests", "pip", vec!["requests"]),
            ("pip3 install --break-system-packages numpy", "pip3", vec!["numpy"]),
            ("python3 -m pip install --user rich", "pip", vec!["rich"]),
            ("npm install -g typescript", "npm", vec!["typescript"]),
            ("pnpm add --global tsx", "pnpm", vec!["tsx"]),
            ("yarn global add serve", "yarn", vec!["serve"]),
            ("bash -c 'apt-get install carla'", "apt-get", vec!["carla"]),
            ("timeout 60 snap install carla", "snap", vec!["carla"]),
        ] {
            let found = installs(cmd);
            assert_eq!(found.len(), 1, "{cmd}: {found:?}");
            assert_eq!(found[0].manager, manager, "{cmd}");
            assert_eq!(found[0].packages, pkgs, "{cmd}");
        }
    }

    #[test]
    fn queries_and_project_work_are_not_installs() {
        for cmd in [
            "apt list --installed | grep carla",
            "apt-cache search carla",
            "apt show carla",
            "dpkg -l | grep carla",
            "dnf search carla",
            "pacman -Ss carla",
            "pacman -Qi carla",
            "pacman -Si carla",
            "flatpak list",
            "flatpak search carla",
            "snap find carla",
            "pip install -r requirements.txt",
            "pip list",
            "npm install",
            "npm install left-pad",
            "echo apt install carla",
            "grep 'apt-get install' notes.md",
            "which flatpak",
        ] {
            assert!(installs(cmd).is_empty(), "{cmd}: {:?}", installs(cmd));
            assert!(install_reason(cmd).is_none(), "{cmd}");
        }
    }

    #[test]
    fn the_reason_names_the_manager_and_the_packages() {
        assert_eq!(install_reason("apt-get install -y carla 2>&1 | tail -5").unwrap(), "installs software (apt-get: carla): asks every time");
        assert_eq!(install_reason("pacman -Syu").unwrap(), "installs software (pacman: no package named): asks every time");
        let many = install_reason("apt install a b c d e f g").unwrap();
        assert!(many.ends_with("(apt: a, b, c, d, e and 2 more): asks every time"), "{many}");
        // A hidden character in a package name is shown, not passed on to the card as it is.
        assert!(install_reason("apt install ca\u{202e}rla").unwrap().contains("caU+202Erla"));
    }
}
