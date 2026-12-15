//! factory.md section 6.6: the owner's next words about the outcome he was told: later, a question about it, a new wish.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_core::protocol::{Message, Via};

use super::interview::Reply;
use super::subject::{snapshot, Subjects};
use super::tests::Conv;
use crate::tickets::desk::tests::{rig_with, Rig};
use crate::tickets::desk::Phase;
use crate::tickets::outcome::{Event, Outcome, Outcomes};
use crate::tickets::Kind;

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
