//! The app's APK through the real Gateway (remote.md section 8.5, scenario S-remote-24): who gets it, who does not, and what the audit log
//! says of it.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::remote_pass::{request, Paired};
use super::*;

const SIZE: usize = 24 * 1024 * 1024;

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn app() -> Vec<u8> {
    (0..SIZE as u32).map(|n| (n % 251) as u8).collect()
}

/// The app in the release, as `scripts/install.sh --with-apk` leaves it; `sha`: what its description says.
fn put(folder: &Path, app: &[u8], sha: &str) {
    std::fs::create_dir_all(folder).unwrap();
    let said = json!({"versionCode": 7, "versionName": "0.0.4", "commit": format!("{COMMIT}{}", "0".repeat(28)), "bytes": app.len(), "sha256": sha, "signerSha256": "ab".repeat(32)});
    for (name, bytes) in [("kagent.apk", app), ("kagent.json", said.to_string().as_bytes())] {
        std::fs::write(folder.join(name), bytes).unwrap();
        std::fs::set_permissions(folder.join(name), std::fs::Permissions::from_mode(0o644)).unwrap(); // not a program
    }
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program: a folder
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paired_phone_gets_the_app_and_nobody_else_does() {
    let app = app();
    let s = Stage::up_with(|folder| put(folder, &app, &sha256(&app))).await;
    let p = Paired::new(&s).await;
    let version = p.ask("GET /gateway/version", "", b"").await;
    let apk = &version.json()["apk"];
    assert_eq!((version.status, &apk["versionCode"], &apk["bytes"], &apk["signerSha256"]), (200, &json!(7), &json!(SIZE), &json!("ab".repeat(32))), "{}", version.json());
    let file = p.ask("GET /gateway/apk", "", b"").await;
    assert_eq!((file.status, json!(sha256(&file.body))), (200, apk["sha256"].clone()), "the bytes are those of the description");

    // A phone that was never paired: without a certificate and with one of its own making. And the pairing listener has no such route.
    let qr = s.code().await;
    let (pin, stranger) = (qr["f"].as_str().unwrap(), Phone::new());
    let key = rcgen::KeyPair::try_from(stranger.device_pkcs8.as_slice()).unwrap();
    let mut params = rcgen::CertificateParams::default();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params.distinguished_name.push(rcgen::DnType::CommonName, p.id.as_str());
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
    let own = params.self_signed(&key).unwrap().der().clone();
    for path in ["/gateway/version", "/gateway/apk"] {
        let ask = format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
        assert_eq!(talk(s.port, pin, None, &ask).await, "", "{path}");
        assert_eq!(talk(s.port, pin, Some((&own, &stranger.device_pkcs8)), &ask).await, "", "{path}");
        assert_eq!(talk(s.pairing, pin, None, &ask).await, "", "{path}: not while pairing");
    }

    // The phone goes out in the middle of a download: the rest never comes, and it does not get in again.
    let mut io = p.connect().await.unwrap();
    io.write_all(&request("GET /gateway/apk", "", b"")).await.unwrap();
    let mut got = vec![0; 1000];
    io.read_exact(&mut got).await.unwrap();
    assert!(got.starts_with(b"HTTP/1.1 200 "));
    assert_eq!(s.daemon.window(Method::DELETE, &format!("/api/remote/devices/{}", p.id), json!({})).await.0, 200);
    // An answer on its way has 300 ms to end (section 10.1): the phone takes nothing meanwhile, so what still comes is what lay between them.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut rest = Vec::new();
    // Cut off, with or without a word.
    let _ = tokio::time::timeout(Duration::from_secs(20), io.read_to_end(&mut rest)).await.expect("the connection ends");
    assert!(rest.len() < SIZE / 2, "{} bytes came after the revoke", rest.len());
    for path in ["/gateway/version", "/gateway/apk"] {
        let again = async {
            let mut io = p.connect().await?;
            io.write_all(&request(&format!("GET {path}"), "", b"")).await?;
            let mut out = Vec::new();
            io.read_to_end(&mut out).await?;
            Ok::<_, std::io::Error>(out)
        };
        assert!(again.await.map_or(true, |out| out.is_empty()), "{path}: a revoked phone gets nothing");
    }

    let told: Vec<Value> = s.audit().into_iter().filter(|l| l["event"] == "apkDownload").collect();
    assert_eq!(told.len(), 2, "{told:?}");
    for line in told {
        assert!(line["remoteSession"].as_str().is_some_and(|id| id.starts_with("rs_")), "{line}");
        assert_eq!((&line["device"], &line["versionCode"], &line["bytes"]), (&json!({"id": p.id, "name": "Pixel 9"}), &json!(7), &json!(SIZE)));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paired_phone_is_told_plainly_that_there_is_no_update() {
    let nothing = |_: &Path| {};
    let wrong = |folder: &Path| put(folder, b"the app", &sha256(b"another app"));
    for (what, prepare) in [("no file", &nothing as &dyn Fn(&Path)), ("a file that is not the one of its description", &wrong)] {
        let s = Stage::up_with(prepare).await;
        let p = Paired::new(&s).await;
        let version = p.ask("GET /gateway/version", "", b"").await;
        assert_eq!((version.status, &version.json()["apk"]), (200, &Value::Null), "{what}");
        assert_eq!(p.ask("GET /gateway/apk", "", b"").await.code(), (404, "not_found".into()), "{what}");
        assert!(s.audit().iter().all(|l| l["event"] != "apkDownload"), "{what}");
    }
}
