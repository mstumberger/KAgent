//! factory.md section 6.6: the owner's next words about the outcome he was told, and the spoken go (security work). A go is read back
//! first and starts the build only on his second go, from his own transcript, with the plan's hash; nothing else starts anything.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_core::protocol::{Message, Via};

use super::interview::Reply;
use super::subject::{classify, snapshot, Said, Subjects, NO_SUBJECT};
use super::tests::Conv;
use crate::tickets::desk::tests::{rig_with, Rig};
use crate::tickets::desk::tests_go::build_rig;
use crate::tickets::desk::Phase;
use crate::tickets::outcome::{Event, Outcome, Outcomes};
use crate::tickets::{By, Kind, Update};

const S: &str = "voice-1";
const WAIT: Duration = Duration::from_millis(300);

struct Talk {
    r: Rig,
    conv: Arc<Conv>,
    heard: Arc<Mutex<String>>,
    out: Arc<Outcomes>,
    subjects: Subjects,
    key: String,
}

/// A ready ticket planned by the fake `claude`, its outcome made by the desk, and the owner who asked for it earlier.
async fn talk(r: Rig) -> Talk {
    let conv = Arc::new(Conv::default());
    r.tickets.attach_conversation(conv.clone());
    let out = Outcomes::new(r.tickets.clone(), r.events.clone(), r.dir.path().join("data/outcomes.json"));
    r.desk.attach_outcomes(out.clone());
    // Earlier in the session he said "go" about something else: it is never an answer to the outcome.
    conv.0.lock().unwrap().extend([Message::user("add a parser test").with_via(Via::Voice), Message::user("go").with_via(Via::Voice)]);
    let t = r.create(Kind::Project, None);
    r.phase(&t.key, Phase::Planned).await;
    let end = Instant::now() + Duration::from_secs(10);
    while !out.all().iter().any(|o| o.event == Event::PlanReady) {
        assert!(Instant::now() < end, "the desk made no outcome");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Talk { r, conv, heard: Default::default(), out, subjects: Subjects::default(), key: t.key }
}

impl Talk {
    fn outcome(&self) -> Outcome {
        self.out.all().into_iter().find(|o| o.event == Event::PlanReady).unwrap()
    }

    /// The outcome is told: the subject is set with his utterances of now, and the model's turn that said it ends.
    async fn told(&self, o: Outcome) {
        let known = snapshot(&self.r.tickets, S, "").await;
        self.subjects.set(S, o, known);
        self.subjects.turn_end(S);
    }

    /// The owner says `text` (a finished utterance).
    fn says(&self, text: &str) {
        self.conv.0.lock().unwrap().push(Message::user(text).with_via(Via::Voice));
        self.subjects.heard(S);
    }

    /// The live model calls `hand_off {words}` in this turn.
    async fn call(&self, words: &str) -> Option<Reply> {
        self.subjects.called(S);
        let heard = self.heard.clone();
        self.subjects.resolve(&self.r.desk, &self.r.tickets, S, words, &move || heard.lock().unwrap().clone(), WAIT).await
    }

    fn phase(&self) -> Phase {
        self.r.desk.entry(&self.key).phase
    }
}

#[tokio::test]
async fn go_after_the_read_back_starts_one_build_with_the_plan_the_owner_heard() {
    let t = talk(build_rig().await).await;
    let o = t.outcome();
    t.told(o.clone()).await;
    t.says("Go.");
    let Some(Reply::Confirm { say }) = t.call("go").await else { panic!("the first go is read back") };
    assert_eq!(say, format!("I start building {} by the plan you heard. Say go, or no.", t.key));
    assert_eq!((t.phase(), t.r.starts()), (Phase::Planned, vec!["plan".to_string()]), "nothing started on the first go");
    t.subjects.turn_end(S); // the model said the read-back
    t.says("Yes, go.");
    let Some(Reply::Started { key, say }) = t.call("yes go").await else { panic!("the second go starts the build") };
    let e = t.r.desk.entry(&t.key);
    assert_eq!((key.as_str(), e.phase), (t.key.as_str(), Phase::Building));
    let run = e.build_run.clone().unwrap();
    assert!(say.contains(&run), "{say}");
    assert!(t.r.notes(&t.key).contains(&format!("Go by the owner (by voice): run {run} builds plan 1.")), "{:?}", t.r.notes(&t.key));
    assert_eq!(e.plan_hash, o.plan_hash, "bound to the plan he heard");
    // One build: the subject is spent, another go starts nothing.
    assert_eq!(t.call("go").await, Some(Reply::NotDone { output: NO_SUBJECT.into() }));
    let end = Instant::now() + Duration::from_secs(30);
    while t.r.starts().len() < 2 {
        assert!(Instant::now() < end, "the build never started its worker: {:?}", t.r.starts());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(t.r.starts(), ["plan", "edit"]);
}

#[tokio::test]
async fn a_go_the_owner_did_not_say_a_go_after_another_subject_and_a_yes_to_another_question_start_nothing() {
    let t = talk(rig_with("ok").await).await;
    // Text of the plan or the frame that says "go": the model calls hand_off with it, but the owner said nothing after the outcome.
    t.told(t.outcome()).await;
    assert!(matches!(t.call("go").await, Some(Reply::NotDone { .. })), "his old \"go\" before the outcome is no answer");
    assert!(t.subjects.has(S), "the outcome still waits for his words");
    t.subjects.turn_end(S); // that turn of the model ended
    // He speaks of something else: his turn ends with no hand_off, the outcome is no longer the subject.
    t.says("what is the weather tomorrow");
    t.subjects.turn_end(S);
    assert!(!t.subjects.has(S));
    t.says("go");
    assert_eq!(t.call("go").await, Some(Reply::NotDone { output: NO_SUBJECT.into() }));
    // Told again; then another question is asked (a spoken confirmation, a card): his yes is that question's.
    t.told(t.outcome()).await;
    t.subjects.end(S);
    t.says("yes");
    assert_eq!(t.call("yes").await, Some(Reply::NotDone { output: NO_SUBJECT.into() }));
    // A no after the read-back: nothing starts.
    t.told(t.outcome()).await;
    t.says("go ahead");
    assert!(matches!(t.call("go ahead").await, Some(Reply::Confirm { .. })));
    t.subjects.turn_end(S);
    t.says("no, not now");
    assert_eq!(t.call("no").await, Some(Reply::Later { say: format!("I did not start {}: it waits for your go on its ticket.", t.key) }));
    assert_eq!(t.phase(), Phase::Planned, "nothing ever started");
}

#[tokio::test]
async fn a_security_plan_a_stale_plan_and_an_outcome_without_a_plan_send_him_to_the_window() {
    // A plan that names a safety file: the desk marks it, the spoken go is refused before any read-back.
    let r = rig_with("ok").await;
    r.plan_says("## Plan\n1. Change crates/kagent-core/src/permission/engine.rs.");
    let t = talk(r).await;
    assert!(t.outcome().security);
    t.told(t.outcome()).await;
    t.says("go");
    let Some(Reply::Window { say }) = t.call("go").await else { panic!("security needs the click") };
    assert!(say.contains("needs your click in the window: it touches the safety of the system"), "{say}");
    assert_eq!(t.phase(), Phase::Planned);

    // The ticket changed after he heard the plan: stale, even after the read-back.
    let t = talk(rig_with("ok").await).await;
    t.told(t.outcome()).await;
    t.says("go");
    assert!(matches!(t.call("go").await, Some(Reply::Confirm { .. })));
    t.r.tickets.update(&t.key, Update { title: Some("Add two parser tests".into()), ..Default::default() }, By::Owner).unwrap();
    t.subjects.turn_end(S);
    t.says("go");
    let Some(Reply::Window { say }) = t.call("go").await else { panic!("a stale plan is not started") };
    assert!(say.contains("the plan changed after you heard it"), "{say}");
    assert_eq!(t.phase(), Phase::Planned);

    // A build outcome has nothing to go to; a ruled project's plan needs the click.
    let mut done = t.outcome();
    done.event = Event::BuildDone;
    done.plan_hash = None;
    t.told(done).await;
    t.says("yes");
    let Some(Reply::Window { say }) = t.call("yes").await else { panic!() };
    assert!(say.contains("nothing of it waits for a go"), "{say}");
    let mut ruled = t.outcome();
    ruled.ruled = true;
    t.told(ruled).await;
    t.says("go");
    let Some(Reply::Window { say }) = t.call("go").await else { panic!() };
    assert!(say.contains("rule"), "{say}");
}

#[tokio::test]
async fn later_and_a_question_about_it_are_answered_from_the_outcome() {
    let t = talk(rig_with("ok").await).await;
    let o = t.outcome();
    t.told(o.clone()).await;
    t.says("what did it change?");
    let Some(Reply::About { say }) = t.call("what did it change").await else { panic!() };
    assert_eq!(say, format!("{} The whole plan is on {} in the window.", o.text(), t.key));
    assert!(t.subjects.has(S), "his next utterance is still about it");
    t.subjects.turn_end(S);
    t.says("later");
    assert_eq!(t.call("later").await, Some(Reply::Later { say: format!("{} waits on its ticket.", t.key) }));
    assert!(!t.subjects.has(S));
    // A new wish is the interview's, not the outcome's.
    t.told(o).await;
    t.says("make the overlay stop flickering when it opens");
    assert_eq!(t.call("make the overlay stop flickering when it opens").await, None);
    assert!(!t.subjects.has(S));
}

#[test]
fn a_go_with_a_not_in_it_and_a_question_are_no_go() {
    for t in ["please do not start that one now", "I don't want you to build it", "wait, do not go yet please", "never start that", "don't start until I read it", "prosim ne začni še s tem", "start without me? no"] {
        assert_eq!(classify(t), Said::Later, "{t}");
    }
    for t in ["what do you build first", "which files do you start with", "kaj naredi ta plan"] {
        assert_eq!(classify(t), Said::About, "{t}");
    }
    for t in ["go", "yes, go", "go ahead", "start building it", "začni", "kar začni"] {
        assert_eq!(classify(t), Said::Go, "{t}");
    }
    assert_eq!(classify("make it stop flickering when the window opens"), Said::Other);
}

#[tokio::test]
async fn after_the_read_back_only_a_short_go_starts_the_build() {
    let t = talk(rig_with("ok").await).await;
    t.told(t.outcome()).await;
    t.says("go");
    assert!(matches!(t.call("go").await, Some(Reply::Confirm { .. })));
    t.subjects.turn_end(S);
    t.says("please do not start that one now");
    assert!(matches!(t.call("please do not start that one now").await, Some(Reply::Later { .. })));
    assert_eq!(t.phase(), Phase::Planned);
    t.told(t.outcome()).await;
    t.says("go");
    assert!(matches!(t.call("go").await, Some(Reply::Confirm { .. })));
    t.subjects.turn_end(S);
    t.says("and then start the music in the kitchen");
    assert!(matches!(t.call("and then start the music in the kitchen").await, Some(Reply::Confirm { .. })), "a longer sentence is read back again");
    assert_eq!(t.phase(), Phase::Planned, "nothing started");
}

/// Pipeline voice (voice.md section 12, amendment 2026-12-16): no live model and no turns; each utterance is stored as his voice turn
/// and offered to the subject as it stands. The same word twice is two answers (two utterances), KAgent's own stored reply is never his
/// word, and the go is still read back before anything starts.
#[tokio::test]
async fn pipeline_voice_answers_from_his_stored_utterances_one_by_one() {
    let t = talk(build_rig().await).await;
    let o = t.outcome();
    let known = snapshot(&t.r.tickets, S, "").await;
    t.subjects.set(S, o.clone(), known);
    t.conv.0.lock().unwrap().push(Message::user("go").with_via(Via::Voice));
    let none = || String::new();
    let Some(Reply::Confirm { say }) = t.subjects.resolve(&t.r.desk, &t.r.tickets, S, "go", &none, WAIT).await else { panic!("read back first") };
    assert_eq!(t.phase(), Phase::Planned, "nothing started on the first go");
    // KAgent's read-back is stored too: it says "go", and it is no answer of his.
    t.conv.0.lock().unwrap().push(Message::assistant(say, Vec::new()).with_via(Via::Voice));
    assert!(matches!(t.subjects.resolve(&t.r.desk, &t.r.tickets, S, "go", &none, WAIT).await, Some(Reply::NotDone { .. })), "no new word of his");
    assert_eq!(t.phase(), Phase::Planned);
    t.conv.0.lock().unwrap().push(Message::user("go").with_via(Via::Voice));
    let Some(Reply::Started { key, .. }) = t.subjects.resolve(&t.r.desk, &t.r.tickets, S, "go", &none, WAIT).await else { panic!("his second go starts it") };
    assert_eq!((key, t.r.desk.entry(&t.key).phase, t.r.desk.entry(&t.key).plan_hash), (t.key.clone(), Phase::Building, o.plan_hash));
}
