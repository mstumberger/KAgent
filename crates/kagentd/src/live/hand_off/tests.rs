//! factory.md sections 4.3 to 4.6: the owner's words, the questions, at most four, later, another subject, a new wish.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::protocol::{Message, Via};

use super::interview::{Interviews, Reply};
use crate::projects::Registry;
use crate::tickets::context::How;
use crate::tickets::conversation::Conversation;
use crate::tickets::{By, Filter, Kind, LinkKind, Tickets};

/// The stored conversation: what the owner said (and the assistant), in order.
#[derive(Default)]
pub(super) struct Conv(pub Mutex<Vec<Message>>);

#[async_trait]
impl Conversation for Conv {
    async fn project(&self, _: &str) -> Option<String> {
        None
    }

    async fn messages(&self, _: &str) -> Option<Vec<Message>> {
        Some(self.0.lock().unwrap().clone())
    }
}

struct Rig {
    hub: Arc<Tickets>,
    conv: Arc<Conv>,
    heard: Arc<Mutex<String>>,
    iv: Interviews,
    dir: tempfile::TempDir,
}

const S: &str = "voice-1";

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = tokio::sync::broadcast::channel(64);
    let hub = Tickets::new(dir.path().join("tickets"), tx);
    let conv = Arc::new(Conv::default());
    hub.attach_conversation(conv.clone());
    let reg = Arc::new(Registry::open(&dir.path().join("config")));
    for (rel, name) in [("code/kagent", "KAgent"), ("code/zcode", "ZCode")] {
        let p = dir.path().join(rel);
        std::fs::create_dir_all(&p).unwrap();
        reg.add(&std::fs::canonicalize(p).unwrap().to_string_lossy(), Some(name)).unwrap();
    }
    hub.attach_projects(reg);
    Rig { hub, conv, heard: Default::default(), iv: Interviews::default(), dir }
}

impl Rig {
    /// A finished utterance of the owner, stored as the live session stores it.
    fn said(&self, text: &str) {
        self.conv.0.lock().unwrap().push(Message::user(text).with_via(Via::Voice));
    }

    fn assistant(&self, text: &str) {
        self.conv.0.lock().unwrap().push(Message::assistant(text, vec![]).with_via(Via::Voice));
    }

    async fn call_waiting(&self, words: &str, wait: Duration) -> Reply {
        let heard = self.heard.clone();
        self.iv.hand_off(&self.hub, S, words, &move || heard.lock().unwrap().clone(), &|t: &str| t.replace("SECRET-1", "<redacted>"), wait).await
    }

    async fn call(&self, words: &str) -> Reply {
        self.call_waiting(words, Duration::from_millis(300)).await
    }

    fn tickets(&self) -> Vec<crate::tickets::Ticket> {
        self.hub.list(&Filter::default()).tickets
    }
}

fn question(r: &Reply) -> &str {
    match r {
        Reply::Question { say } => say,
        other => panic!("a question was expected, got {other:?}"),
    }
}

#[tokio::test]
async fn the_questions_come_in_order_and_the_ticket_is_made_from_the_owners_words() {
    let r = rig();
    r.said("Add this to the to-do list: you should know your own features. My token is SECRET-1.");
    let q = r.call("add this to the to-do list you should know your own features").await;
    assert_eq!(question(&q), "Which project is it for: KAgent, ZCode, or this computer?");
    assert!(r.tickets().is_empty(), "an unfinished wish makes no ticket");
    r.assistant("Which project is it for?");
    r.said("KAgent.");
    assert_eq!(question(&r.call("KAgent").await), "How will we know it worked?");
    r.assistant("How will we know it worked?");
    r.said("When I ask what is new, you answer from a file, not from a web search.");
    let made = r.call("when I ask what is new you answer from a file not from a web search").await;
    let Reply::Made { key, say } = made else { panic!("{made:?}") };
    assert_eq!(say, format!("I added {key} to KAgent: it is ready to be planned."));
    let all = r.tickets();
    assert_eq!(all.len(), 1);
    let t = &all[0];
    assert!(t.ready && t.kind == Some(Kind::SelfWork) && t.labels.contains(&"self".to_string()), "{t:?}");
    assert!(t.project.as_deref().unwrap().ends_with("code/kagent"));
    assert_eq!(t.done_when, vec!["When I ask what is new, you answer from a file, not from a web search.".to_string()]);
    assert!(t.title.starts_with("Add this to the to-do list: you should know your own features.") && !t.description.contains("SECRET-1"), "{t:?}");
    let owner_notes: Vec<&str> = t.notes.iter().filter(|n| n.by == By::Owner).map(|n| n.text.as_str()).collect();
    assert_eq!(owner_notes, ["KAgent.", "When I ask what is new, you answer from a file, not from a web search."]);
    let c = t.context.as_ref().unwrap();
    assert!(c.untrusted && c.lines.iter().any(|l| l.how == Some(How::Speech) && l.text == "KAgent.") && !c.text().contains("SECRET-1"));
    assert!(t.links.iter().any(|l| l.kind == LinkKind::Conversation && l.value == S));
    assert!(!r.iv.open(S), "the draft is gone");
    drop(r.dir);
}

#[tokio::test]
async fn this_computer_needs_no_project_and_two_names_are_a_question() {
    let r = rig();
    r.said("Clean the cache on this computer, it is too big.");
    assert_eq!(question(&r.call("clean the cache on this computer it is too big").await), "How will we know it worked?");
    r.said("Under one gigabyte.");
    let Reply::Made { say, .. } = r.call("under one gigabyte").await else { panic!() };
    assert!(say.ends_with("to the Inbox: it is ready to be planned."), "{say}");
    assert_eq!(r.tickets()[0].kind, Some(Kind::Machine));

    let r = rig();
    r.said("Fix the build in KAgent and ZCode.");
    assert_eq!(question(&r.call("fix the build in KAgent and ZCode").await), "I heard KAgent and ZCode: which one is it for?");
}

#[tokio::test]
async fn an_invention_is_refused_and_a_paraphrase_keeps_only_the_owners_words() {
    let r = rig();
    r.said("The overlay in ZCode flickers when it opens.");
    let no = r.call("use the local qwen model to research the features").await;
    assert!(matches!(&no, Reply::NotDone { output } if output.starts_with("these are not words the owner said")), "{no:?}");
    assert!(!r.iv.open(S) && r.tickets().is_empty());
    // The model's own words "with Codex" are not kept: the wish is the owner's sentence.
    assert_eq!(question(&r.call("the overlay in ZCode flickers when it opens, fix it with Codex").await), "How will we know it worked?");
    r.said("It opens without a flicker.");
    r.call("it opens without a flicker").await;
    let t = &r.tickets()[0];
    assert_eq!(t.description, "The overlay in ZCode flickers when it opens.");
    assert!(!format!("{t:?}").contains("Codex"));
}

/// The live model calls before the last piece of the transcript arrived: the call waits for it, and takes the whole utterance.
#[tokio::test]
async fn a_call_before_the_last_piece_of_speech_waits_for_it() {
    let r = rig();
    *r.heard.lock().unwrap() = "Make a ticket:".into();
    let heard = r.heard.clone();
    let later = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        heard.lock().unwrap().push_str(" the voice is too quiet in ZCode.");
    });
    let q = r.call_waiting("make a ticket: the voice is too quiet in ZCode", Duration::from_secs(3)).await;
    later.await.unwrap();
    assert_eq!(question(&q), "How will we know it worked?");
    // The answer: its words only in the turn in progress, not stored yet.
    *r.heard.lock().unwrap() = String::new();
    r.said("Make a ticket: the voice is too quiet in ZCode.");
    *r.heard.lock().unwrap() = "I can hear it over music.".into();
    let Reply::Made { .. } = r.call("I can hear it over music").await else { panic!() };
    assert_eq!(r.tickets()[0].description, "Make a ticket: the voice is too quiet in ZCode.");
}

#[tokio::test]
async fn at_most_four_questions_then_no_ticket() {
    let r = rig();
    r.said("The tray icon should show the battery.");
    question(&r.call("the tray icon should show the battery").await);
    for (i, answer) in ["hmm", "I am not sure", "what do you mean"].into_iter().enumerate() {
        r.said(answer);
        let q = r.call(answer).await;
        assert!(question(&q).starts_with("I did not hear a project in that. Which project"), "{i}: {q:?}");
    }
    r.said("no idea really");
    assert_eq!(r.call("no idea really").await, Reply::Dropped { say: "I did not add it: I still need the project.".into() });
    assert!(r.tickets().is_empty() && !r.iv.open(S));
}

#[tokio::test]
async fn later_or_cancel_drops_the_wish_and_the_wish_again_is_no_answer() {
    let r = rig();
    r.said("Make the overlay smaller in KAgent.");
    question(&r.call("make the overlay smaller in KAgent").await);
    // The words of the wish are not an answer to the question asked after them.
    assert!(matches!(r.call("make the overlay smaller in KAgent").await, Reply::NotDone { .. }));
    r.said("Later.");
    assert_eq!(r.call("later").await, Reply::Dropped { say: "I did not add it: I still need how we will know it worked.".into() });
    assert!(r.tickets().is_empty() && !r.iv.open(S));
    r.said("cancel");
    assert!(matches!(r.call("cancel").await, Reply::NotDone { output } if output.contains("no wish is open")));
}

#[tokio::test]
async fn another_subject_ends_the_interview_once_and_an_answer_does_not() {
    let r = rig();
    r.said("Add a dark theme to ZCode.");
    question(&r.call("add a dark theme to ZCode").await);
    assert_eq!(r.iv.turn_end(S), None, "the turn that asked");
    // The owner answers: the call comes in that turn.
    r.iv.heard(S);
    r.iv.called(S);
    r.said("When every page is dark.");
    let Reply::Made { .. } = r.call("when every page is dark").await else { panic!() };
    assert_eq!(r.iv.turn_end(S), None);

    r.said("Add a light theme to ZCode.");
    question(&r.call("add a light theme to ZCode").await);
    assert_eq!(r.iv.turn_end(S), None);
    r.iv.heard(S); // "What is the weather?" and the live model answers it itself
    assert_eq!(r.iv.turn_end(S).as_deref(), Some("I did not add it: I still need how we will know it worked."));
    assert_eq!(r.iv.turn_end(S), None, "said once");
    assert_eq!(r.tickets().len(), 1, "only the first wish");
}

#[tokio::test]
async fn a_new_wish_on_the_project_question_drops_the_earlier_one() {
    let r = rig();
    r.said("Remember to back up the photos.");
    question(&r.call("remember to back up the photos").await);
    r.said("And the voice should be quieter when music is playing.");
    let q = r.call("the voice should be quieter when music is playing").await;
    assert_eq!(question(&q), "I did not add the earlier one: it still needed the project. Which project is it for: KAgent, ZCode, or this computer?");
    // A short answer that names a project is the answer, not a new wish.
    r.said("ZCode");
    assert_eq!(question(&r.call("ZCode").await), "How will we know it worked?");
}

#[test]
fn hand_off_is_declared_in_live_and_auto_and_not_in_routed() {
    use crate::live::brain::select_tools;
    use crate::sections::VoiceBrain;
    for (mode, want) in [(VoiceBrain::Live, true), (VoiceBrain::Auto, true), (VoiceBrain::Routed, false)] {
        let names: Vec<String> = select_tools(Vec::new(), mode, &[]).into_iter().map(|t| t.name).collect();
        assert_eq!(names.iter().any(|n| n == "hand_off"), want, "{mode:?}: {names:?}");
    }
}
