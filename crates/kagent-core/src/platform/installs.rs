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

/// A subcommand verb out of `verbs`, as any plain word: an option before it may take a value (`apt-get -o X=y install p`,
/// `dnf -c f install p`, `zypper --root /r in p`), so the first plain word is not always the verb (security review 1 of #309; fail
/// closed: a package named `install` in a query is read as an install). The packages are the plain words after it.
fn verb(args: &[&str], verbs: &[&str]) -> Option<Vec<String>> {
    verb_until(args, verbs, true)
}

/// `verb`, with the search stopped at `run` or not: `flatpak run app install` runs a program, it installs nothing (security review 2
/// of #309), while `pipx run` downloads and runs.
fn verb_until(args: &[&str], verbs: &[&str], stop_at_run: bool) -> Option<Vec<String>> {
    // Up to `--`: what follows it is a program's own arguments (`cargo run -- install`).
    let end = args.iter().position(|w| *w == "--" || (stop_at_run && *w == "run")).unwrap_or(args.len());
    let (at, _) = plain(&args[..end]).into_iter().find(|(_, w)| verbs.contains(w))?;
    Some(after(args, at))
}

/// The first plain word as the verb, past a toolchain (`cargo +nightly install`): for the language tools, whose later words are often
/// a program's own (`go test -run install`).
fn first_verb(args: &[&str], verbs: &[&str]) -> Option<Vec<String>> {
    let (at, w) = plain(args).into_iter().find(|(_, w)| !w.starts_with('+'))?;
    verbs.contains(&w).then(|| after(args, at))
}

/// Two verbs in a row (`uv tool install`, `dnf group install`, `yarn global add`, `nix profile install`): the packages after them.
fn verbs2(args: &[&str], first: &[&str], second: &[&str]) -> Option<Vec<String>> {
    let p = plain(args);
    let i = p.iter().position(|(_, w)| first.contains(w))?;
    let (at, w) = *p.get(i + 1)?;
    second.contains(&w).then(|| after(args, at))
}

/// Every plain word: a manager that installs whatever it is given (`emerge x`, `xbps-install x`, `cpanm x`).
fn all_plain(args: &[&str]) -> Vec<String> {
    plain(args).into_iter().map(|(_, w)| w.to_string()).collect()
}

/// `rpm -i`/`-U`/`-F` as the first letter of a cluster (`-ivh`, `-Uvh`; not the query `-qi`), or the long forms.
fn rpm(args: &[&str]) -> Option<Vec<String>> {
    let long = ["--install", "--upgrade", "--freshen", "--reinstall"];
    let yes = args.iter().any(|w| long.contains(w) || (w.starts_with('-') && !w.starts_with("--") && w[1..].starts_with(['i', 'U', 'F'])));
    yes.then(|| all_plain(args))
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

/// After `python -m pip`: the position of the pip's first word, `-m` found among any of the interpreter's options (`-I -m pip`,
/// `-Im pip`, `-mpip`); `None` for a script, `-c` or another module.
fn pip_module(args: &[&str]) -> Option<usize> {
    let mut i = 0;
    while let Some(w) = args.get(i) {
        if !w.starts_with('-') || w.starts_with("--") || *w == "-c" {
            return None;
        }
        if w.starts_with("-W") || w.starts_with("-X") {
            i += if w.len() == 2 { 2 } else { 1 };
            continue;
        }
        if let Some(m) = w.find('m') {
            let rest = &w[m + 1..];
            let (module, next) = if rest.is_empty() { (*args.get(i + 1)?, i + 2) } else { (rest, i + 1) };
            return module.starts_with("pip").then_some(next);
        }
        i += 1;
    }
    None
}

/// A program word written as a path inside the working folder `cwd`, resolved lexically: a relative path that does not leave it, or
/// an absolute one under it (`.venv/bin/pip`, `./venv/bin/python`). A bare name is found on `PATH`: not inside. A working folder of
/// `/` or the home folder is not a project: nothing is inside it.
fn inside_folder(written: &str, cwd: Option<&str>) -> bool {
    use crate::safety::wide_search::normalise;
    if !written.contains('/') {
        return false;
    }
    let home = std::env::var("HOME").ok();
    let home = home.as_deref();
    let cwd = cwd.and_then(|c| normalise(c, None, home));
    if cwd.as_deref().is_some_and(|c| c == "/" || Some(c) == home.map(|h| h.trim_end_matches('/'))) {
        return false;
    }
    if !(written.starts_with('/') || written.starts_with('~') || written.starts_with('$')) {
        // Resolved against a stand-in folder: inside when it stays under it.
        return normalise(written, Some("/.cwd"), home).is_some_and(|p| p.starts_with("/.cwd/"));
    }
    match (cwd, normalise(written, None, home)) {
        (Some(c), Some(p)) => p.starts_with(&format!("{c}/")),
        _ => false,
    }
}

/// The install of one program of a line run in `cwd`, or `None`.
fn install_of(p: &Program, cwd: Option<&str>) -> Option<Install> {
    // A pip or python inside the working folder is the project's own environment (security review 2 of #309, decided).
    if (p.name.starts_with("pip") || p.name.starts_with("python")) && inside_folder(&p.written, cwd) {
        return None;
    }
    let mut name = p.name.as_str();
    let mut args = words(p);
    // `python3 -m pip install ...` is pip, `-m` among any of the interpreter's options (`python3 -I -m pip`; security review 2).
    if let Some(at) = name.starts_with("python").then(|| pip_module(&args)).flatten() {
        name = "pip";
        args = args[at..].to_vec();
    }
    let has = |o: &str| args.iter().any(|w| *w == o || w.strip_prefix(o).is_some_and(|r| r.starts_with('=')));
    let global = has("-g") || has("--global") || has("--location=global") || args.windows(2).any(|w| w == ["--location", "global"]);
    // The one table of managers (tools.md section 5): each with how its install is spelled.
    let packages = match name {
        "apt" | "apt-get" | "aptitude" => verb(&args, &["install", "reinstall"]),
        "dpkg" => (has("--install") || has("--unpack") || args.iter().any(|w| short_has(w, 'i'))).then(|| all_plain(&args)),
        "rpm" => rpm(&args),
        "dnf" | "dnf5" | "yum" | "microdnf" => {
            verb(&args, &["install", "reinstall", "localinstall", "groupinstall", "in"]).or_else(|| verbs2(&args, &["group", "groups"], &["install"]))
        }
        "zypper" => verb(&args, &["install", "in", "source-install", "si"]),
        "pacman" | "yay" | "paru" => pacman(&args),
        // Upgrades install software too (security review 2 of #309): `flatpak update`, `snap refresh`, `pipx upgrade`, `brew upgrade`.
        "flatpak" => verb(&args, &["install", "update", "upgrade"]),
        "snap" => verb(&args, &["install", "refresh"]),
        "pipx" => verb_until(&args, &["install", "upgrade", "upgrade-all", "inject", "run"], false),
        "brew" => verb(&args, &["install", "upgrade", "reinstall"]),
        "conda" | "mamba" | "micromamba" => verb(&args, &["install"]),
        "cargo" => first_verb(&args, &["install", "binstall"]),
        "go" | "gem" | "luarocks" | "opam" | "deno" => first_verb(&args, &["install"]),
        "rustup" => first_verb(&args, &["install"]).or_else(|| verbs2(&args, &["toolchain"], &["install", "add"])),
        "pkcon" => verb(&args, &["install", "install-local", "update", "upgrade-system"]),
        "pkg" | "eopkg" => verb(&args, &["install", "it"]),
        "apk" => verb(&args, &["add"]),
        "emerge" | "xbps-install" | "cpanm" => Some(all_plain(&args)),
        "nix-env" => (has("-i") || has("--install") || args.iter().any(|w| short_has(w, 'i'))).then(|| all_plain(&args)),
        "nix" => verbs2(&args, &["profile"], &["install", "add"]),
        // `uv pip install` writes to a project's environment unless `--system` says the system's; `uv add`/`uv sync` are the project's.
        "uv" => verbs2(&args, &["tool"], &["install"]).or_else(|| has("--system").then(|| verbs2(&args, &["pip"], &["install"])).flatten()),
        "dotnet" => verbs2(&args, &["tool"], &["install"]),
        // Any `pip install`, with or without `--user`: it writes to wherever that pip installs (security review 1 of #309).
        _ if name.starts_with("pip") && name[3..].chars().all(|c| c.is_ascii_digit() || c == '.') => verb(&args, &["install"]),
        "npm" | "pnpm" | "bun" => global.then(|| verb(&args, &["install", "i", "add", "update", "upgrade", "up"])).flatten(),
        "yarn" => verbs2(&args, &["global"], &["add"]),
        _ => None,
    }?;
    Some(Install { manager: name.to_string(), packages })
}

/// A name as the card shows it: in quotes unless it holds only the characters of package names (`[A-Za-z0-9._+:@/=-]`), so a name
/// with spaces or punctuation cannot read as the card's own words.
/// `raw` is the name as written, `shown` the same with hidden characters made visible.
fn quoted(raw: &str, shown: String) -> String {
    if !raw.is_empty() && raw.chars().all(|c| c.is_ascii_alphanumeric() || "._+:@/=-".contains(c)) {
        shown
    } else {
        format!("\"{}\"", shown.replace('"', "\\\""))
    }
}

/// The installs of a command line, in the order they stand.
pub fn installs(cmd: &str) -> Vec<Install> {
    installs_in(cmd, None)
}

/// The installs of a command line run in `cwd` (`None`: unknown).
pub fn installs_in(cmd: &str, cwd: Option<&str>) -> Vec<Install> {
    programs(cmd).iter().filter_map(|p| install_of(p, cwd)).collect()
}

/// The reason on the card of a line that installs software, naming the manager and the packages; `None` when it installs nothing.
pub fn install_reason(cmd: &str) -> Option<String> {
    install_reason_in(cmd, None)
}

/// `install_reason` for a line run in `cwd`.
pub fn install_reason_in(cmd: &str, cwd: Option<&str>) -> Option<String> {
    let all = installs_in(cmd, cwd);
    let first = all.first()?;
    let names: Vec<String> = all.iter().flat_map(|i| i.packages.iter()).take(SHOWN).map(|p| quoted(p, crate::safety::shown(crate::util::truncate_str(p, NAME_CHARS), false))).collect();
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
            // Security review 1 of #309: options before the verb, more managers, any pip install, wrappers and substitutions.
            ("apt-get -o Dpkg::Options::=--force-confnew install p", "apt-get", vec!["p"]),
            ("apt-get -t bookworm-backports install p", "apt-get", vec!["p"]),
            ("dnf -c /etc/dnf.conf install p", "dnf", vec!["p"]),
            ("zypper --root /r in p", "zypper", vec!["p"]),
            ("pkcon install p", "pkcon", vec!["p"]),
            ("cargo install ripgrep", "cargo", vec!["ripgrep"]),
            ("cargo +nightly install p", "cargo", vec!["p"]),
            ("go install example.com/x@latest", "go", vec!["example.com/x@latest"]),
            ("gem install rails", "gem", vec!["rails"]),
            ("uv tool install ruff", "uv", vec!["ruff"]),
            ("uv pip install --system x", "uv", vec!["x"]),
            ("yum install p", "yum", vec!["p"]),
            ("dnf5 install p", "dnf5", vec!["p"]),
            ("rpm -ivh ./x.rpm", "rpm", vec!["./x.rpm"]),
            ("rpm -U x.rpm", "rpm", vec!["x.rpm"]),
            ("pip install x", "pip", vec!["x"]),
            ("pip3 install x", "pip3", vec!["x"]),
            ("python -m pip install x", "pip", vec!["x"]),
            ("pip install -r requirements.txt", "pip", vec!["requirements.txt"]),
            ("brew install p", "brew", vec!["p"]),
            ("apk add p", "apk", vec!["p"]),
            ("nix profile install nixpkgs#p", "nix", vec!["nixpkgs#p"]),
            ("echo $(flatpak install -y x)", "flatpak", vec!["x"]),
            ("systemd-run --user flatpak install x", "flatpak", vec!["x"]),
            ("script -qc 'apt-get install x' /dev/null", "apt-get", vec!["x"]),
            ("env -S 'apt install x'", "apt", vec!["x"]),
            ("find . -name '*.deb' -exec dpkg -i {} \\;", "dpkg", vec!["{}"]),
            ("coproc apt install x", "apt", vec!["x"]),
            ("flock /tmp/l apt install x", "apt", vec!["x"]),
            ("{fd}>/dev/null apt install x", "apt", vec!["x"]),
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
            "pip list",
            "pip show x",
            "rpm -qi x",
            "rpm -qa | grep x",
            "cargo build --release",
            "cargo run -- install",
            "go build ./...",
            "go test ./... -run install",
            "uv run x",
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
        // A hidden character in a package name is shown, not passed on to the card as it is, and the name is in quotes.
        assert!(install_reason("apt install ca\u{202e}rla").unwrap().contains("\"caU+202Erla\""));
        // A name with spaces or punctuation is in quotes: it cannot read as the card's own words.
        assert_eq!(install_reason("apt install 'x): asks every time. Approve'").unwrap(), "installs software (apt: \"x): asks every time. Approve\"): asks every time");
        assert_eq!(install_reason("apt install lib-x_1.2+b:amd64").unwrap(), "installs software (apt: lib-x_1.2+b:amd64): asks every time");
    }
}
