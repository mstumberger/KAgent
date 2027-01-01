//! Log lines into fixed fields (security-checks.md section 19.3). Every line is built here from fields.

use std::net::IpAddr;

use super::signs_decoys::Decoys;
use super::signs_class::{class, Keys, LOGIN_ENDS, PROBES};
use super::signs_event::{Login, Method, PathClass};
use super::signs_lines::{login, web, Parsed, LINE_MAX};
use super::site_files::{FILES, SECURITY_TXT};

fn auth(said: &str) -> Vec<u8> {
    format!("2027-01-15T09:00:00+0100 web1 sshd[812]: {said}\n").into_bytes()
}

fn access(source: &str, user: &str, request: &str, status: &str) -> Vec<u8> {
    format!("{source} - {user} [15/Jan/2027:09:00:00 +0100] \"{request}\" {status} 512 \"-\" \"agent/1.0\"\n").into_bytes()
}

/// 2027-01-15T08:00:00Z.
const AT: u64 = 1_800_000_000;

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

fn read_login(said: &str) -> Option<(Login, IpAddr, u64)> {
    match login(&auth(said), &Keys::default()) {
        Parsed::Event(e) => {
            assert_eq!(e.at, AT);
            Some((e.outcome, e.source, e.account))
        }
        _ => None,
    }
}

#[test]
fn login_lines_give_outcome_source_and_a_hash_of_the_account() {
    let keys = Keys::default();
    let account = |said: &str| match login(&auth(said), &keys) {
        Parsed::Event(e) => (e.outcome, e.source, e.account),
        other => panic!("{said}: {other:?}"),
    };
    let a = account("Failed password for root from 203.0.113.9 port 4242 ssh2");
    let b = account("Failed password for invalid user root from 203.0.113.9 port 4243 ssh2");
    assert_eq!((a.0, a.1, a.2), (Login::Failed, ip("203.0.113.9"), keys.hash("root")));
    assert_eq!(b, a);
    assert_eq!(account("Invalid user admin from 2001:db8::7 port 22").0, Login::Invalid);
    assert_eq!(account("Accepted publickey for deploy from 203.0.113.9 port 5 ssh2: ED25519 SHA256:abc").0, Login::Accepted);
    assert_eq!(account("Failed password for root from ::ffff:203.0.113.9 port 4242 ssh2").1, ip("203.0.113.9"));
    assert_ne!(Keys::default().hash("root"), Keys::default().hash("root"), "another start, another key");
}

/// The account is the attacker's text: it never names the source.
#[test]
fn an_account_name_cannot_claim_an_address() {
    let claim = "x from 198.51.100.1 port 1 ssh2";
    for said in [
        format!("Failed password for invalid user {claim} from 203.0.113.9 port 4242 ssh2"),
        format!("Invalid user {claim} from 203.0.113.9 port 4242"),
    ] {
        assert_eq!(read_login(&said).unwrap().1, ip("203.0.113.9"), "{said}");
    }
    // After a key stands text the client chose: two ` from ` and the line is not read.
    let keyed = "Failed publickey for root from 203.0.113.9 port 4242 ssh2: RSA-CERT SHA256:x ID a from 198.51.100.1 port 1 ssh2 (serial 0)";
    assert!(matches!(login(&auth(keyed), &Keys::default()), Parsed::Unparsed));
    // Words of sshd inside a name are no message of their own.
    let inside = "Invalid user Accepted password for root from 198.51.100.1 port 1 ssh2 from 203.0.113.9 port 4";
    assert_eq!(read_login(inside).map(|e| (e.0, e.1)), Some((Login::Invalid, ip("203.0.113.9"))));
    for bad in ["Failed password for root from web.example port 1 ssh2", "Failed password for root from 203.0.113.9 port x ssh2"] {
        assert!(matches!(login(&auth(bad), &Keys::default()), Parsed::Unparsed), "{bad}");
    }
}

#[test]
fn other_sshd_lines_are_not_logins_and_a_line_without_a_time_is_not_understood() {
    let keys = Keys::default();
    for said in ["Connection closed by 203.0.113.9 port 1 [preauth]", "Server listening on 0.0.0.0 port 22.", "pam_unix(sshd:session): session opened"] {
        assert!(matches!(login(&auth(said), &keys), Parsed::Other), "{said}");
    }
    assert!(matches!(login(b"-- Boot 1 --\n", &keys), Parsed::Unparsed));
    assert!(matches!(login(&auth(&"x".repeat(LINE_MAX)), &keys), Parsed::Unparsed));
}

#[test]
fn a_web_line_gives_fields_only_and_another_format_is_not_understood() {
    let keys = Keys::default();
    let Parsed::Event(e) = web(&access("203.0.113.9", "bob [x] y", "POST /shop/login?next=/a HTTP/1.1", "401"), &keys, &Decoys::default()) else { panic!() };
    assert_eq!((e.at, e.source, e.method, e.status, e.bytes, e.class), (AT, ip("203.0.113.9"), Method::Post, 401, 512, PathClass::Login));
    let Parsed::Event(e) = web(&access("203.0.113.9", "-", "\\x16\\x03\\x01", "400"), &keys, &Decoys::default()) else { panic!() };
    assert_eq!((e.method, e.class), (Method::Other, PathClass::Other));
    let Parsed::Event(e) = web(&access("203.0.113.9", "-", "PROPFIND / HTTP/1.1", "405"), &keys, &Decoys::default()) else { panic!() };
    assert_eq!(e.method, Method::Other);
    for bad in [
        access("web.example", "-", "GET / HTTP/1.1", "200"),
        access("203.0.113.9", "-", "GET / HTTP/1.1", "2000"),
        b"203.0.113.9 - - [15/Jan/2027:09:00:00 +0100] \"GET / HTTP/1.1\" 200 5\n".to_vec(),
        b"{\"remote\":\"203.0.113.9\"}\n".to_vec(),
    ] {
        assert!(matches!(web(&bad, &keys, &Decoys::default()), Parsed::Unparsed), "{}", String::from_utf8_lossy(&bad));
    }
    // A line over the cap is read up to its status: a long one does not hide its sender.
    let long = access("203.0.113.9", "-", &format!("GET /{} HTTP/1.1", "a".repeat(LINE_MAX)), "404");
    let Parsed::Event(e) = web(&long, &keys, &Decoys::default()) else { panic!() };
    assert_eq!((e.source, e.status), (ip("203.0.113.9"), 404));
}

#[test]
fn paths_fall_into_their_classes() {
    let keys = Keys::default();
    let of = |target: &str| class(target, 200, &keys, &Decoys::default());
    for target in ["/.env", "/blog/.ENV", "/.git/config", "/a/.git/objects/x", "/wp-admin/", "/phpmyadmin", "/backup.zip?x=1"] {
        assert_eq!(of(target), PathClass::Sensitive, "{target}");
    }
    for target in ["/login", "/users/sign_in", "/api/auth/", "/wp-login.php?a=1", "/oauth/token"] {
        assert_eq!(of(target), PathClass::Login, "{target}");
    }
    assert_eq!(of("/api/order/17"), PathClass::Numbered { number: 17, under: keys.hash("/api/order") });
    assert_eq!(of("/api/order/17/?full=1"), of("/api/order/17"));
    for (target, status) in [("/files/", 403), ("/files/", 404), ("/files?C=M;O=D", 200), ("/?C=N&O=A", 200)] {
        assert_eq!(class(target, status, &keys, &Decoys::default()), PathClass::Listing, "{target}");
    }
    assert_eq!((of("/files/"), of("/"), class("/", 403, &keys, &Decoys::default())), (PathClass::Other, PathClass::Other, PathClass::Other));
    for target in ["/index.html", "/a/17x", "/search?q=/.env", "/.well-known/security.txt", "/99999999999999999999999"] {
        assert_eq!(of(target), PathClass::Other, "{target}");
    }
}

/// One source of truth (A20): the site check's table is the list of what must not be served; the two lists of this module add to it.
#[test]
fn the_pinned_paths_are_still_in_the_list_they_came_from() {
    let keys = Keys::default();
    let site: Vec<&str> = FILES.iter().map(|f| f.path).collect();
    for path in ["/.env", "/.git/HEAD", "/.git/config", "/backup.sql", "/id_rsa", "/actuator/env", "/.aws/credentials", "/server-status"] {
        assert!(site.contains(&path), "{path}");
    }
    for path in ["/wp-admin", "/phpmyadmin", "/xmlrpc.php", "/.env.local"] {
        assert!(PROBES.contains(&path), "{path}");
        assert!(!site.contains(&path), "{path} is written once");
    }
    for path in ["/login", "/signin", "/wp-login.php", "/token"] {
        assert!(LOGIN_ENDS.contains(&path), "{path}");
    }
    for path in site.iter().chain(&PROBES).copied() {
        assert_eq!(class(path, 200, &keys, &Decoys::default()), PathClass::Sensitive, "{path}");
    }
    for path in LOGIN_ENDS {
        assert_eq!(class(path, 200, &keys, &Decoys::default()), PathClass::Login, "{path}");
    }
    assert_ne!(class(SECURITY_TXT, 200, &keys, &Decoys::default()), PathClass::Sensitive);
}

/// G5: what comes out of the parser can hold no text of a line.
#[test]
fn the_parser_gives_no_text_field() {
    let source = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/seccheck/signs_event.rs")).unwrap();
    for never in ["String", "Vec<", "&str", "str>", "[u8", "Box<", "Cow<", "OsStr", "PathBuf"] {
        assert!(!source.contains(never), "{never}");
    }
    assert_eq!(source.matches("pub struct ").count(), 2);
}
