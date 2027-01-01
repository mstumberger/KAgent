use super::rig::proven;
use super::{watch, FRIEND, SERVER};
use crate::mailwatch::gate::{decide, headers, one_address, Reject, BAD_HEADERS, NOT_ALLOWED, NOT_ONE_FROM, NOT_PROVEN};
use crate::tasks::store::policy::Word;

fn no(word: Word, reason: &'static str) -> Result<String, Reject> {
    Err(Reject { word, reason })
}

fn block(lines: &[&str]) -> Vec<u8> {
    (lines.join("\r\n") + "\r\n\r\n").into_bytes()
}

fn pass() -> String {
    format!("Authentication-Results: {SERVER}; dmarc=pass header.from=example.org")
}

#[test]
fn a_proven_message_of_an_allowed_sender_passes() {
    assert_eq!(decide(&watch(), &proven(FRIEND)), Ok(FRIEND.to_string()));
    assert_eq!(decide(&watch(), &block(&[&pass(), "FROM: BILLING@Example.ORG"])), Ok(FRIEND.to_string()));
}

#[test]
fn one_address_is_one_plain_address_and_nothing_else() {
    for (value, want) in [(" a@b.example ", Some("a@b.example")), ("Ann Lee <Ann.Lee@B.example>", Some("ann.lee@b.example")), ("\"Lee, Ann (x)\" <a@b.example>", Some("a@b.example")), ("=?UTF-8?B?w4Q=?= <a@b.example>", Some("a@b.example"))] {
        assert_eq!(one_address(value).as_deref(), want, "{value}");
    }
    for bad in ["", "a@b.example, c@d.example", "a@b.example (Ann)", "Team: a@b.example;", "<a@b.example> <c@d.example>", "<a@b.example> trailing", "a@b.example <c@d.example", "\"a\"@b.example", "a@[10.0.0.1]", "a b@c.example", "Ann <a@b.example", "a@b", "\"open <a@b.example>"] {
        assert_eq!(one_address(bad), None, "{bad}");
    }
}

#[test]
fn a_name_or_a_reply_address_of_a_friend_does_not_make_a_stranger_one() {
    let w = watch();
    let named = format!("From: \"{FRIEND}\" <mallory@evil.example>");
    assert_eq!(decide(&w, &block(&[&pass(), &named])), no(Word::Filtered, NOT_ALLOWED));
    let reply = format!("Reply-To: {FRIEND}");
    assert_eq!(decide(&w, &block(&[&pass(), "From: mallory@evil.example", &reply, &format!("Sender: {FRIEND}")])), no(Word::Filtered, NOT_ALLOWED));
}

#[test]
fn not_exactly_one_from_address_is_not_a_message() {
    let w = watch();
    let from = format!("From: {FRIEND}");
    assert_eq!(decide(&w, &block(&[&pass(), &from, "From: mallory@evil.example"])), no(Word::InvalidMessage, NOT_ONE_FROM));
    assert_eq!(decide(&w, &block(&[&pass(), &format!("From: {FRIEND}, mallory@evil.example")])), no(Word::InvalidMessage, NOT_ONE_FROM));
    assert_eq!(decide(&w, &block(&[&pass(), "Subject: none"])), no(Word::InvalidMessage, NOT_ONE_FROM));
}

#[test]
fn only_the_topmost_header_of_the_owners_server_proves() {
    let w = watch();
    let from = format!("From: {FRIEND}");
    let fail = format!("Authentication-Results: {SERVER}; dmarc=fail header.from=example.org");
    // The sender's forged header lies under the real one.
    assert_eq!(decide(&w, &block(&[&fail, &pass(), &from])), no(Word::Filtered, NOT_PROVEN));
    // The real one passes whatever lies under it, and whatever another server said above it.
    assert_eq!(decide(&w, &block(&["Authentication-Results: other.example; dmarc=fail header.from=example.org", &pass(), &fail, &from])), Ok(FRIEND.to_string()));
    // A header of another server proves nothing, and none at all neither.
    assert_eq!(decide(&w, &block(&["Authentication-Results: evil.example; dmarc=pass header.from=example.org", &from])), no(Word::Filtered, NOT_PROVEN));
    assert_eq!(decide(&w, &block(&[&from])), no(Word::Filtered, NOT_PROVEN));
    // A header above the server's that cannot be read may be the server's: nothing is proven.
    assert_eq!(decide(&w, &block(&["Authentication-Results: (open comment", &pass(), &from])), no(Word::Filtered, NOT_PROVEN));
}

#[test]
fn the_proof_is_for_the_domain_of_the_from_address_and_only_pass_counts() {
    let w = watch();
    let from = format!("From: {FRIEND}");
    for results in ["dmarc=pass header.from=evil.example", "dmarc=pass", "dmarc=none header.from=example.org", "dmarc=temperror header.from=example.org", "dmarc=permerror header.from=example.org", "spf=pass smtp.mailfrom=example.org; dkim=pass header.d=example.org", "spf=fail (dmarc=pass header.from=example.org)"] {
        let header = format!("Authentication-Results: {SERVER}; {results}");
        assert_eq!(decide(&w, &block(&[&header, &from])), no(Word::Filtered, NOT_PROVEN), "{results}");
    }
}

#[test]
fn a_block_that_is_no_header_block_is_refused() {
    assert_eq!(headers(b" folded first line\r\n\r\n"), None);
    assert_eq!(headers(b"no colon here\r\n\r\n"), None);
    assert_eq!(headers(b"Bad Name: x\r\n\r\n"), None);
    assert_eq!(headers(&vec![b'a'; 64 * 1024 + 1]), None);
    assert_eq!(decide(&watch(), b"no colon here\r\n\r\n"), no(Word::InvalidMessage, BAD_HEADERS));
    // What comes after the empty line is the body and is not looked at.
    let all = headers(b"Subject: a\r\n b\r\nFrom: x@y.example\r\n\r\nFrom: z@y.example\r\n").unwrap();
    assert_eq!(all, vec![("subject".to_string(), " a b".to_string()), ("from".to_string(), " x@y.example".to_string())]);
}
