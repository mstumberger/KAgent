//! The interview in chat (factory.md section 8.1): what a refused `tickets add` tells the model to show the owner. The card is the
//! `ask_owner` card; this module only words its input from the daemon's missing list, so the model passes it on unchanged.

use serde_json::{json, Value};

use super::context::LATER;
use super::kind::{Kind, Missing};
use super::resolve::{self, Resolved};
use super::Tickets;

/// The option that means the ticket is about this computer.
pub const THIS_COMPUTER: &str = "This computer";
/// The projects offered as options (the card holds twelve, with `This computer` and `Later`).
const PROJECT_OPTIONS: usize = 10;

/// The input of `ask_owner` for the first missing item.
pub(super) fn card(hub: &Tickets, kind: Kind, first: Missing, asked: Option<&str>, resolved: Option<&Resolved>) -> Value {
    match first {
        Missing::Project => {
            let question = match (asked, resolved) {
                (Some(a), Some(Resolved::Unknown)) => format!("There is no project called {a:?}. Which project is it for?"),
                (Some(a), Some(Resolved::Ambiguous(c))) => {
                    let c: Vec<String> = c.iter().map(|(n, p)| format!("{n} ({p})")).collect();
                    format!("{a:?} matches {}. Which one is it for?", c.join(" and "))
                }
                _ => "Which project is it for?".to_string(),
            };
            let mut options: Vec<Value> = resolve::names(hub).into_iter().take(PROJECT_OPTIONS).map(|n| json!({"label": n})).collect();
            if kind != Kind::SelfWork {
                options.push(json!({"label": THIS_COMPUTER, "description": "work on this computer, in no project"}));
            }
            options.push(json!({"label": LATER, "description": "do not add it now"}));
            json!({"questions": [{"question": question, "header": "Project", "options": options}]})
        }
        Missing::DoneWhen => json!({"questions": [{
            "question": "How will we know it worked?",
            "header": "Done when",
            "options": [{"label": LATER, "description": "do not add it now; or type the answer in Other"}]
        }]}),
    }
}

/// What the model is told to do next: show this card, then add again with the answer; or stop on `Later`.
pub(super) fn next_step(card: &Value, first: Missing) -> String {
    let still = match first {
        Missing::Project => "the project",
        Missing::DoneWhen => "how we will know it worked",
    };
    format!(
        "show the owner this card with ask_owner, exactly as it is: {card}\n\
         Then call add again. His answer goes into answers, exactly as the card returned it. A project he picked is project (by that name); \
         {THIS_COMPUTER} is kind machine and no project; a line for done when is done_when. \
         If he answers {LATER} or dismisses the card, call nothing else and say once: \"I did not add it: I still need {still}.\" \
         If you cannot show a card (a chat that has no screen), ask him in plain words and pass his reply."
    )
}
