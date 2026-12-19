//! The count of a conversation's actions since the owner's last message (home-assistant.md section 6.6): a model that loops, or text
//! that tells it to switch everything again and again, stops at `home.maxActsPerTurn` until the owner speaks or writes.

use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
pub struct Budget {
    /// By conversation: the owner's turns seen (`tools::message::owner_turns`) and the actions since.
    acts: Mutex<HashMap<String, (u64, u32)>>,
}

impl Budget {
    /// Whether `session` may run one more action now; `count` takes it.
    pub fn take(&self, session: &str, max: u32, count: bool) -> Result<(), String> {
        let turns = kagent_core::tools::message::owner_turns(session);
        let mut acts = self.acts.lock().unwrap();
        if acts.len() > 2000 {
            acts.clear();
        }
        let e = acts.entry(session.to_string()).or_insert((turns, 0));
        if e.0 != turns {
            *e = (turns, 0);
        }
        if e.1 >= max {
            return Err(format!("not executed: {max} actions since the owner's last message (home.maxActsPerTurn). Nothing was sent to Home Assistant; tell the owner what is left and wait for their answer."));
        }
        if count {
            e.1 += 1;
        }
        Ok(())
    }
}
