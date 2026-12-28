//! The statement, the header and the proof of a Step-up, and the broker that asks for it (remote.md section 9).

use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::audit::remote::scope;
use crate::permission::{ApprovalKind, ApprovalVia, PermissionBroker};
use crate::tool::Risk;

const MACHINE: &str = "m_0123456789abcdef";

struct Key(EcdsaKeyPair);

impl Key {
    fn new() -> Self {
        let random = SystemRandom::new();
        let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random).unwrap();
        Self(EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, made.as_ref(), &random).unwrap())
    }

    fn public(&self) -> String {
        URL_SAFE_NO_PAD.encode([&P256[..], self.0.public_key().as_ref()].concat())
    }

    fn header(&self, id: &str, text: &str) -> String {
        format!("{id}.{}", URL_SAFE_NO_PAD.encode(self.0.sign(&SystemRandom::new(), text.as_bytes()).unwrap()))
    }
}

fn phone(id: &str) -> RemoteOrigin {
    RemoteOrigin { device: id.into(), name: "Pixel".into(), remote_session: Some("rs_00000001".into()), ..Default::default() }
}

fn now() -> Now {
    Now { wall: DateTime::from_timestamp(1_798_000_000, 900_000_000).unwrap(), steady: Instant::now() }
}

fn request(method: &str, target: &str) -> Subject {
    Subject::Request { method: method.into(), target: target.into() }
}

fn approval(id: &str, decision: Allow) -> Subject {
    Subject::Approval { request_id: id.into(), decision }
}

fn card(id: &str) -> ApprovalRequest {
    ApprovalRequest {
        request_id: id.into(), session_id: "s".into(), call_id: "c".into(), tool: "package".into(), kind: ApprovalKind::Tool, input: json!({"z": 1, "a": "x"}), summary: "upgrade".into(), reason: String::new(),
        risk: Risk::High, privileged: true, destructive: false, can_remember: true, rule_key: String::new(), preview: None, agent: None, root_action: false, voice_ok: false, click_only: false, widens: false,
    }
}

#[test]
fn the_statement_is_the_one_of_the_page() {
    let c = Challenge::new(request("PUT", "/api/settings?a=b"), sha256(b""), &phone("d_1a2b3c4d"), now()).unwrap();
    assert_eq!(c.expires().timestamp(), 1_798_000_060);
    let want = format!(
        "KAgent Step-up v1\nmachine: {MACHINE}\ndevice: d_1a2b3c4d\nkind: request\nsubject: PUT /api/settings?a=b\ndecision: -\ndigest: e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\nnonce: {}\nexpires: 1798000060\n",
        c.nonce
    );
    assert_eq!(c.statement(MACHINE), want);
    assert!(is_sha256(&c.nonce) && c.id.len() == ID_CHARS);
    let other = Challenge::new(request("PUT", "/api/settings?a=b"), sha256(b""), &phone("d_1a2b3c4d"), now()).unwrap();
    assert!(other.id != c.id && other.nonce != c.nonce, "random each time");
    let c = Challenge::new(approval("r-1", Allow::AllowAlways), sha256(b"card"), &phone("d_1a2b3c4d"), now()).unwrap();
    assert!(c.statement(MACHINE).contains("\nkind: approval\nsubject: r-1\ndecision: allowAlways\ndigest: "));
}

/// Two different questions never have one text: what is no clean part gets no challenge, and the clean ones are read back from the text.
#[test]
fn a_statement_says_one_thing_only() {
    let clean = [
        request("POST", "/api/a"),
        request("POST", "/api/a?b=c%0Adecision:%20allowOnce"),
        request("PUT", "/api/a"),
        request("DELETE", "/api/a:%20-"),
        approval("a", Allow::AllowOnce),
        approval("a", Allow::AllowSession),
        approval("b", Allow::AllowOnce),
        approval("a-b", Allow::AllowOnce),
    ];
    let mut seen = std::collections::HashSet::new();
    for subject in &clean {
        assert!(subject.is_clean(), "{subject:?}");
        let text = statement(MACHINE, "d_1a2b3c4d", subject, &sha256(b""), &sha256(b"n"), 7);
        let parts: Vec<_> = text.strip_suffix('\n').unwrap().split('\n').map(|l| l.split_once(": ").unwrap_or(("", l))).collect();
        assert_eq!(parts.iter().map(|p| p.0).collect::<Vec<_>>(), ["", "machine", "device", "kind", "subject", "decision", "digest", "nonce", "expires"]);
        let back = match parts[3].1 {
            "approval" => approval(parts[4].1, serde_json::from_value(json!(parts[5].1)).unwrap()),
            _ => {
                let (method, target) = parts[4].1.split_once(' ').unwrap();
                request(method, target)
            }
        };
        assert_eq!(back, *subject);
        assert!(seen.insert(text));
    }
    let long = format!("/{}", "a".repeat(MOST_TARGET));
    for odd in [
        request("POST", "/api/a\ndecision: allowOnce"),
        request("POST", "/api/a b"),
        request("POST", "/api/\u{17e}"),
        request("POST", "api/a"),
        request("POST", ""),
        request("POST", &long),
        request("POST /x", "/api/a"),
        request("post", "/api/a"),
        approval("a\nb", Allow::AllowOnce),
        approval("a/b", Allow::AllowOnce),
        approval("", Allow::AllowOnce),
        approval(&"a".repeat(129), Allow::AllowOnce),
    ] {
        assert!(Challenge::new(odd.clone(), sha256(b""), &phone("d_1a2b3c4d"), now()).is_none(), "{odd:?}");
    }
    for digest in ["", "00", &sha256(b"").to_uppercase()] {
        assert!(Challenge::new(clean[0].clone(), digest.into(), &phone("d_1a2b3c4d"), now()).is_none());
    }
}

#[test]
fn a_header_of_another_shape_is_none() {
    let id = "su_0123456789abcdef";
    assert!(Presented::read(&format!("{id}.{}", "A".repeat(96))).is_some_and(|p| p.id == id));
    let long = format!("{id}.{}", "A".repeat(97));
    for odd in ["", ".", id, "su_0123456789abcdef.", "su_0123456789abcde.AA", "su_0123456789ABCDEF.AA", "xx_0123456789abcdef.AA", "su_0123456789abcdef.A=", "su_0123456789abcdef.A.B", " su_0123456789abcdef.AA", long.as_str()] {
        assert!(Presented::read(odd).is_none(), "{odd}");
    }
}

#[test]
fn it_is_over_after_sixty_seconds_on_either_clock() {
    let start = now();
    let c = Challenge::new(request("POST", "/api/a"), sha256(b""), &phone("d_1a2b3c4d"), start).unwrap();
    let at = |wall: i64, steady: u64| Now { wall: DateTime::from_timestamp(1_798_000_000 + wall, 0).unwrap(), steady: start.steady + Duration::from_secs(steady) };
    assert!(!c.is_over(at(59, 59)));
    assert!(c.is_over(at(60, 0)), "the machine slept: the steady clock stood still");
    assert!(c.is_over(at(-500, 60)), "the wall clock was set back");
    assert!(c.is_for(&phone("d_1a2b3c4d")) && !c.is_for(&phone("d_00000002")));
    assert!(!c.is_for(&RemoteOrigin { remote_session: Some("rs_00000002".into()), ..phone("d_1a2b3c4d") }), "another Remote session");
    assert!(!c.is_for(&RemoteOrigin { remote_session: None, ..phone("d_1a2b3c4d") }));
}

#[test]
fn only_the_step_up_key_over_exactly_this_proves_it() {
    let (key, device_key) = (Key::new(), Key::new());
    let (target, digest) = (request("PUT", "/api/settings"), sha256(b"{}"));
    let ask = || Challenge::new(target.clone(), digest.clone(), &phone("d_1a2b3c4d"), now()).unwrap();
    let prove = |signer: &Key, text: &dyn Fn(&Challenge) -> String, subject: &Subject, digest: &str| {
        let c = ask();
        let header = signer.header(&c.id, &text(&c));
        c.proves(MACHINE, subject, digest, &key.public(), Presented::read(&header).unwrap()).err()
    };
    let right = |c: &Challenge| c.statement(MACHINE);
    assert_eq!(prove(&key, &right, &target, &digest), None);
    assert_eq!(prove(&device_key, &right, &target, &digest), Some(Wrong::Signature), "the device key");
    for other in [request("POST", "/api/settings"), request("PUT", "/api/settings?"), request("PUT", "/api/setting"), approval("r", Allow::AllowOnce)] {
        assert_eq!(prove(&key, &right, &other, &digest), Some(Wrong::Mismatch), "{other:?}");
    }
    assert_eq!(prove(&key, &right, &target, &sha256(b"{ }")), Some(Wrong::Mismatch), "one byte of the body");
    for line in 0..9 {
        let changed = |c: &Challenge| {
            let mut lines: Vec<String> = c.statement(MACHINE).split('\n').map(str::to_string).collect();
            lines[line].push('0');
            lines.join("\n")
        };
        assert_eq!(prove(&key, &changed, &target, &digest), Some(Wrong::Signature), "line {line}");
    }
    let c = ask();
    let header = key.header(&c.id, &c.statement(MACHINE));
    assert_eq!(c.proves("m_ffffffffffffffff", &target, &digest, &key.public(), Presented::read(&header).unwrap()).err(), Some(Wrong::Signature), "another machine");
    for bad in ["", "su", &key.public()[..40]] {
        let c = ask();
        let header = key.header(&c.id, &c.statement(MACHINE));
        assert_eq!(c.proves(MACHINE, &target, &digest, bad, Presented::read(&header).unwrap()).err(), Some(Wrong::Signature), "a key that is none");
    }
}

/// A proof of `by` for the card as `shown`, with this decision.
fn proof(by: &RemoteOrigin, shown: &ApprovalRequest, decision: Allow) -> StepUpProof {
    let key = Key::new();
    let (subject, digest) = (approval(&shown.request_id, decision), sha256(content(shown).unwrap().as_bytes()));
    let c = Challenge::new(subject.clone(), digest.clone(), by, now()).unwrap();
    let header = key.header(&c.id, &c.statement(MACHINE));
    c.proves(MACHINE, &subject, &digest, &key.public(), Presented::read(&header).unwrap()).ok().unwrap()
}

#[test]
fn the_content_of_a_card_is_canonical_and_whole() {
    let text = content(&card("r")).unwrap();
    assert!(text.starts_with(r#"{"callId":"c","canRemember":true,"#) && text.contains(r#""input":{"a":"x","z":1}"#), "{text}");
    let back: ApprovalRequest = serde_json::from_str(&text).unwrap();
    assert_eq!(content(&back).unwrap(), text);
}

#[tokio::test]
async fn the_broker_takes_a_dangerous_yes_of_a_phone_only_with_its_proof() {
    let broker = PermissionBroker::new(broadcast::channel(16).0, Duration::from_secs(5));
    let up = |request: ApprovalRequest| {
        let b = broker.clone();
        tokio::spawn(async move { b.request_answered(request, &CancellationToken::new()).await })
    };
    let shown = || async {
        while broker.pending().is_empty() {
            tokio::task::yield_now().await;
        }
    };
    let (own, other) = (phone("d_1a2b3c4d"), phone("d_00000002"));
    let cards = &broker;
    let says = |by: &RemoteOrigin, d: ApprovalDecision, p: Option<StepUpProof>| scope(Some(by.clone()), async move { cards.resolve_proven("r", d, p.as_ref()) });
    let once = || ApprovalDecision::AllowOnce;
    let right = || proof(&own, &card("r"), Allow::AllowOnce);

    let wait = up(card("r"));
    shown().await;
    assert_eq!((broker.content("r"), broker.tool_of("r").as_deref(), broker.content("x")), (content(&card("r")), Some("package"), None));
    assert!(!says(&own, once(), None).await, "no proof");
    assert!(!says(&own, once(), Some(proof(&own, &card("q"), Allow::AllowOnce))).await, "another card");
    assert!(!says(&own, once(), Some(proof(&own, &ApprovalRequest { input: json!({"z": 1, "a": "y"}), ..card("r") }, Allow::AllowOnce))).await, "the card changed");
    assert!(!says(&own, ApprovalDecision::AllowAlways, Some(right())).await, "another decision");
    assert!(!says(&own, ApprovalDecision::Answer { answer: Value::Null }, Some(right())).await, "an answer allows a tool call too");
    assert!(!says(&other, once(), Some(right())).await, "another phone");
    let out = phone("d_1a2b3c4d");
    out.stay.end();
    assert!(!says(&out, once(), Some(right())).await, "a phone that is out");
    let spoken = scope(Some(own.clone()), async { broker.resolve_spoken("r", once(), true) || broker.resolve_spoken_since("r", once(), true, Instant::now()) });
    assert!(!spoken.await, "a spoken yes in full");
    assert_eq!(broker.pending().len(), 1, "it still waits");
    assert!(says(&own, once(), Some(right())).await);
    let (decision, via, by) = wait.await.unwrap();
    assert_eq!((decision, via, by.map(|b| (b.device, b.step_up))), (once(), ApprovalVia::Click, Some((own.device.clone(), true))));
    assert!(!says(&own, once(), Some(right())).await, "it was answered");

    // An ordinary card needs none, and its record does not claim one.
    let wait = up(ApprovalRequest { privileged: false, ..card("r") });
    shown().await;
    assert!(says(&own, once(), None).await);
    assert_eq!(wait.await.unwrap().2.map(|b| b.step_up), Some(false));

    // A phone that is out still says no: its turn denies its own cards when it stops.
    let wait = up(card("r"));
    shown().await;
    assert!(says(&out, ApprovalDecision::Deny { reason: None }, None).await);
    wait.await.unwrap();
}
