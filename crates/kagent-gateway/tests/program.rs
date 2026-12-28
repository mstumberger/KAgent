//! The program itself: the exact status and the one line on standard error for each refusal it can reach, and no port open. Everything is
//! in a temporary folder; the owner's settings and daemon are never read.

use std::io::{BufRead, BufReader, Read};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use kagent_core::remote::ACKNOWLEDGEMENT;
use serde_json::{json, Value};

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port()
}

/// A home whose config folder holds these settings; `key`: with a Gateway key.
fn home(remote: &Value, key: bool) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    // Both places: `KAGENT_HOME/config` and, without it, `XDG_CONFIG_HOME/kagent`.
    for config in ["config", "xdg/kagent"] {
        let g = d.path().join(config).join("gateway");
        std::fs::create_dir_all(&g).unwrap();
        std::fs::set_permissions(&g, std::fs::Permissions::from_mode(0o700)).unwrap(); // not a program: a folder
        std::fs::write(d.path().join(config).join("settings.json"), json!({ "remote": remote }).to_string()).unwrap();
        if key {
            let f = g.join("gateway-key.secret");
            std::fs::write(&f, format!("gk_{}", "0b".repeat(32))).unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap(); // not a program
        }
    }
    d
}

fn program(home: &Path, kagent_home: bool) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_kagent-gateway"));
    c.arg("run").env_clear().env("HOME", home).env("XDG_CONFIG_HOME", home.join("xdg")).env("KAGENT_PORT", "17878");
    if kagent_home {
        c.env("KAGENT_HOME", home);
    }
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

/// Status, standard error and standard output of a run that ends by itself.
fn run(home: &Path, kagent_home: bool) -> (i32, String, String) {
    let o = program(home, kagent_home).output().unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (o.status.code().unwrap(), text(o.stderr), text(o.stdout))
}

#[test]
fn each_refusal_is_one_line_and_its_status() {
    let lan = json!({"mode": "lan", "address": "192.168.1.5"});
    let with = |extra: Value| {
        let mut s = lan.clone();
        s.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        s
    };
    let public = |ack: &str| json!({"mode": "public", "address": "203.0.113.5", "publicAcknowledgement": ack});
    let changed = ACKNOWLEDGEMENT.replace("anyone", "anyome");
    let cases = [
        (json!({}), 0, "Remote access is off: nothing was started."),
        (json!({"mode": "off", "address": "nonsense"}), 0, "Remote access is off: nothing was started."),
        (json!({"port": 80}), 10, "refused: the remote-access settings cannot be read: port must be between 1024 and 65535, not 80."),
        (json!({"mode": "vpn"}), 11, "refused: mode vpn needs an address: set it in Settings -> Remote access."),
        (json!({"mode": "public", "address": "::"}), 11, "refused: mode public needs the address the phone connects to: set it in Settings -> Remote access."),
        (with(json!({"address": "my-pc"})), 12, "refused: \"my-pc\" is not an IP address."),
        (with(json!({"address": "0.0.0.0"})), 13, "refused: 0.0.0.0 means every network of this machine. Mode lan listens on one private address only."),
        (with(json!({"address": "169.254.0.1"})), 15, "refused: 169.254.0.1 is not an address the Gateway can use."),
        (with(json!({"address": "203.0.113.5"})), 16, "refused: 203.0.113.5 is a public address. Mode lan takes private addresses only."),
        (with(json!({"address": "100.64.0.5"})), 17, "refused: 100.64.0.5 is a shared carrier or VPN address. Mode lan does not take it; mode vpn does."),
        (public(&changed), 18, "refused: mode public needs the acknowledgement: publicAcknowledgement is missing or not the exact sentence."),
        (public(&format!("{ACKNOWLEDGEMENT} ")), 18, "refused: mode public needs the acknowledgement: publicAcknowledgement is missing or not the exact sentence."),
        (with(json!({"port": 17878})), 19, "refused: port 17878 is already used by the daemon in the settings."),
        (with(json!({"port": 7444})), 19, "refused: port 7444 is already used by pairing in the settings."),
        (with(json!({"pairingAddress": "203.0.113.5"})), 27, "refused: the pairing address 203.0.113.5 is not a private address."),
        (with(json!({"certFile": "/x"})), 20, "refused: the certificate files cannot be used: only one of the two files is set."),
        (lan.clone(), 22, "refused: there is no Gateway key: issue one in Settings -> Remote access."),
    ];
    for (remote, status, sentence) in cases {
        let d = home(&remote, false);
        assert_eq!(run(d.path(), true), (status, format!("kagent-gateway: {sentence}\n"), String::new()), "{remote}");
        assert_eq!(std::fs::read_dir(d.path().join("config/gateway")).unwrap().count(), 0, "{remote}: nothing was written");
    }
}

#[test]
fn missing_settings_and_an_unsafe_file() {
    let d = home(&json!({"mode": "lan", "address": "192.168.1.5"}), true);
    let key = d.path().join("config/gateway/gateway-key.secret");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap(); // not a program
    let (status, err, _) = run(d.path(), true);
    assert_eq!((status, err), (21, format!("kagent-gateway: refused: {} is not safe: readable by others.\n", key.display())));
    let settings = d.path().join("config/settings.json");
    std::fs::remove_file(&settings).unwrap();
    let (status, err, _) = run(d.path(), true);
    assert_eq!((status, err), (10, format!("kagent-gateway: refused: the remote-access settings cannot be read: {}: entity not found.\n", settings.display())));
}

#[test]
fn loopback_without_kagent_home_is_14() {
    let d = home(&json!({"mode": "lan", "address": "127.0.0.1"}), true);
    let (status, err, _) = run(d.path(), false);
    assert_eq!((status, err.as_str()), (14, "kagent-gateway: refused: 127.0.0.1 is this machine itself: no phone can reach it.\n"));
    // KAGENT_PORT is not looked at either: port 17878 is not the daemon's there.
    let d = home(&json!({"mode": "lan", "address": "192.168.1.5", "port": 17878}), false);
    assert_eq!(run(d.path(), false).0, 22);
}

#[test]
fn the_arguments_are_run_version_and_help_only() {
    let call = |args: &[&str]| {
        let d = tempfile::tempdir().unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_kagent-gateway")).args(args).env_clear().env("HOME", d.path()).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8(o.stdout).unwrap())
    };
    let (status, out) = call(&["--version"]);
    let words: Vec<&str> = out.split_whitespace().collect();
    assert_eq!((status, words.len(), words[0], words[1], words[2]), (0, 5, "kagent-gateway", env!("CARGO_PKG_VERSION"), "commit"), "{out}");
    assert!(["clean", "dirty", "unknown"].contains(&words[4]));
    assert_eq!(call(&["--help"]).0, 0);
    for bad in [&[][..], &["start"], &["run", "--port", "1"], &["run", "public"], &["--version", "x"]] {
        assert_eq!(call(bad), (2, String::new()), "{bad:?}");
    }
}

/// A start that is let in and asks for its daemon, on a port nobody has: on a fixed one it would find the daemon somebody runs there.
fn started(home: &Path) -> Child {
    program(home, true).env("KAGENT_PORT", free_port().to_string()).spawn().unwrap()
}

/// Ends the child however the test ends.
struct Kept(Child);

impl Drop for Kept {
    fn drop(&mut self) {
        // Already ended is fine: this only makes sure.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_good_start_without_a_daemon_opens_nothing_and_makes_the_certificate_once() {
    let port = free_port();
    let d = home(&json!({"mode": "lan", "address": "127.0.0.1", "port": port}), true);
    let crt = d.path().join("config/gateway/tls.crt");
    let mut first = None;
    for _ in 0..2 {
        let mut p = Kept(started(d.path()));
        for _ in 0..100 {
            assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err(), "nobody took the Gateway key, and the port is open");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(p.0.try_wait().unwrap().is_none(), "it asks for the daemon for a minute");
        p.0.kill().unwrap();
        let mut log = String::new();
        p.0.stderr.take().unwrap().read_to_string(&mut log).unwrap();
        assert!(!log.contains("0b0b") && !log.contains("PRIVATE"), "{log}");
        let now = std::fs::read(&crt).unwrap();
        assert_eq!(*first.get_or_insert(now.clone()), now);
    }
}

#[test]
fn public_warns_in_the_log_at_every_start() {
    let d = home(&json!({"mode": "public", "address": "203.0.113.5", "publicAcknowledgement": ACKNOWLEDGEMENT}), true);
    for start in 1..=2 {
        let mut p = Kept(started(d.path()));
        // The lines end when the program is stopped, so this cannot wait forever: it warns, or it ends with a refusal.
        let warned = BufReader::new(p.0.stderr.take().unwrap()).lines().map_while(Result::ok).find(|l| l.contains("WARNING") || l.contains("refused"));
        let line = warned.expect("a warning");
        assert!(line.contains(" WARN ") && line.contains("WARNING: remote access is PUBLIC.") && line.contains("203.0.113.5:7443."), "start {start}: {line}");
    }
}

/// The program looks for the app beside itself, in the release it runs from, and starts all the same when that is not one to offer.
#[test]
fn the_app_is_looked_for_in_the_release_of_the_program() {
    // Beside the build: a link to the program needs the same file system, and a link is never "busy" as a copy can be.
    let release = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    for folder in ["bin", "apk"] {
        std::fs::create_dir(release.path().join(folder)).unwrap();
    }
    for folder in ["", "bin", "apk"] {
        std::fs::set_permissions(release.path().join(folder), std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program: a folder
    }
    let exe = release.path().join("bin/kagent-gateway");
    std::fs::hard_link(env!("CARGO_BIN_EXE_kagent-gateway"), &exe).unwrap();
    std::fs::write(release.path().join("apk/kagent.apk"), "the app").unwrap();
    std::fs::set_permissions(release.path().join("apk/kagent.apk"), std::fs::Permissions::from_mode(0o644)).unwrap(); // not a program
    let marker = release.path().join(".kagent-release");
    let d = home(&json!({"mode": "lan", "address": "127.0.0.1", "port": free_port()}), true);
    for (installed, want) in [(false, "no app update is offered: there is none in this release"), (true, "no app update is offered: kagent.json is missing")] {
        if installed {
            std::fs::write(&marker, "kagent-release 1").unwrap();
            std::fs::set_permissions(&marker, std::fs::Permissions::from_mode(0o644)).unwrap(); // not a program
        }
        let mut c = Command::new(&exe);
        c.arg("run").env_clear().env("HOME", d.path()).env("KAGENT_HOME", d.path()).env("KAGENT_PORT", "17878");
        let mut p = Kept(c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap());
        let said = BufReader::new(p.0.stderr.take().unwrap()).lines().map_while(Result::ok).find(|l| l.contains("app update") || l.contains("refused"));
        assert!(said.as_deref().is_some_and(|l| l.contains(want)), "{said:?}");
    }
}

/// The signing key of the app is the owner's and in no file here (section 14.1, scenario S-remote-24.4).
#[test]
fn no_signing_key_is_in_the_repository() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let git = |args: &[&str]| {
        let out = Command::new("git").args(["--no-pager", "--no-optional-locks"]).args(args).current_dir(&root).output().unwrap();
        // 1: `grep` found nothing.
        assert!(matches!(out.status.code(), Some(0 | 1)), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(git(&["ls-files"]).contains("scripts/install.sh"), "the files of the repository are read");
    assert_eq!(git(&["ls-files", "--", "*.jks", "*.keystore", "*.p12", "*.pfx", "*.pepk"]), "");
    let setting = ["(store|key)", "(Password|File)[ =(]+[\"']"].concat();
    assert_eq!(git(&["grep", "-lE", &setting, "--", "*.gradle", "*.kts", "*.properties", "*.sh", "*.py", "*.yml"]), "");
}
