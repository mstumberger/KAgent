//! The buttons of the bot (bots.md section 10, "Buttons that cannot be replayed"). The `callback_data` of a button is
//! `t:<20 random hex digits>`: nothing in it is data. The daemon keeps what a token means, which chat and which message
//! it was made for, and when it stops being good; a press of anything else does nothing.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::telegram_api::{Button, Keyboard};

/// What a button does. It is kept in the daemon, never in the button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Allow once (or Confirm), or Deny, a card of `request`.
    Approval { request: String, allow: bool },
    /// Acknowledge the alert.
    Ack { alert: String },
    /// A button of the menu (bots.md section 11).
    Menu(Menu),
    /// A button of a run (bots.md section 12).
    Run(super::runs_tg::RunAction),
    /// A button of a market alert (bots.md section 11, markets.md section 8).
    Market(MarketPress),
}

/// What the buttons of a market alert ask; the event is named by id, which is a public hash and no data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarketPress {
    /// The full evidence of the event.
    Details(String),
    /// Mute the topics of the event for 4 hours.
    Mute(String),
}

/// What the buttons of the menu ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Menu {
    /// A command by name, as if it was typed.
    Command(&'static str),
    /// A page of a list: `sessions`, `alerts`, `tickets`, `providers`, `models:<providerId>`.
    Page { list: String, page: usize },
    /// Make this conversation the one messages go to.
    PickSession(String),
    /// Set this model on the current conversation.
    SetModel(String),
    /// Open this alert in a new conversation.
    Investigate(String),
    /// Acknowledge this alert from the list.
    AckAlert(String),
    /// Stop every running turn (asked first).
    StopAll,
    /// Leave a question: nothing is done.
    Dismiss,
}

/// How long a token is good.
/// How long the buttons of a list or a question are good.
pub const MENU_TTL: Duration = Duration::from_secs(15 * 60);
/// And those of a card, a plan or a question of a worker.
pub const CARD_TTL: Duration = Duration::from_secs(30 * 60);
/// Tokens kept at most; the oldest groups go first.
const MAX_GROUPS: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not a token of this bot, or one that was used, or a daemon restarted since.
    Unknown,
    Expired,
    /// A token made for another chat or another message.
    Elsewhere,
}

struct Group {
    chat: i64,
    /// Known once the message is sent.
    message: Option<i64>,
    expires: Instant,
    tokens: Vec<String>,
}

#[derive(Default)]
pub struct Buttons {
    tokens: HashMap<String, (Action, u64)>,
    groups: HashMap<u64, Group>,
    next: u64,
}

fn fresh() -> String {
    use rand::Rng;
    let bytes: [u8; 10] = rand::rng().random();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("t:{hex}")
}

/// `data` is `t:` and 20 hex digits.
fn shaped(data: &str) -> bool {
    data.strip_prefix("t:").is_some_and(|hex| hex.len() == 20 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl Buttons {
    /// The keyboard of `rows` (a label and an action each), for a message of `chat`; the group is told the message once it is sent.
    pub fn mint(&mut self, chat: i64, ttl: Duration, now: Instant, rows: Vec<Vec<(String, Action)>>) -> (Keyboard, u64) {
        self.expire(now);
        if self.groups.len() >= MAX_GROUPS {
            if let Some(oldest) = self.groups.iter().min_by_key(|(_, g)| g.expires).map(|(id, _)| *id) {
                self.forget(oldest);
            }
        }
        let id = self.next;
        self.next += 1;
        let mut tokens = Vec::new();
        let rows = rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|(text, action)| {
                        let data = fresh();
                        self.tokens.insert(data.clone(), (action, id));
                        tokens.push(data.clone());
                        Button { text, callback_data: data }
                    })
                    .collect()
            })
            .collect();
        self.groups.insert(id, Group { chat, message: None, expires: now + ttl, tokens });
        (Keyboard(rows), id)
    }

    /// The keyboard `group` made is under message `message`.
    pub fn attach(&mut self, group: u64, message: i64) {
        if let Some(g) = self.groups.get_mut(&group) {
            g.message = Some(message);
        }
    }

    /// A press: the action it stands for, when it is a token of this bot, still good, under the message and in the chat
    /// it was made for. The press uses up every button of its message.
    pub fn take(&mut self, data: &str, chat: i64, message: i64, now: Instant) -> Result<Action, Refusal> {
        if !shaped(data) {
            return Err(Refusal::Unknown);
        }
        let Some((action, group)) = self.tokens.get(data).cloned() else { return Err(Refusal::Unknown) };
        let Some(g) = self.groups.get(&group) else { return Err(Refusal::Unknown) };
        if g.expires <= now {
            self.forget(group);
            return Err(Refusal::Expired);
        }
        if g.chat != chat || g.message != Some(message) {
            return Err(Refusal::Elsewhere);
        }
        self.forget(group);
        Ok(action)
    }

    pub fn forget(&mut self, group: u64) {
        if let Some(g) = self.groups.remove(&group) {
            for token in g.tokens {
                self.tokens.remove(&token);
            }
        }
    }

    /// Every button of the message `message` is dead (it was edited, or its thing is over).
    pub fn forget_message(&mut self, chat: i64, message: i64) {
        let dead: Vec<u64> = self.groups.iter().filter(|(_, g)| g.chat == chat && g.message == Some(message)).map(|(id, _)| *id).collect();
        for id in dead {
            self.forget(id);
        }
    }

    pub fn forget_all(&mut self) {
        self.tokens.clear();
        self.groups.clear();
    }

    /// Whether the keyboard of `group` still works.
    pub fn live(&self, group: u64, now: Instant) -> bool {
        self.groups.get(&group).is_some_and(|g| g.expires > now)
    }

    fn expire(&mut self, now: Instant) {
        let dead: Vec<u64> = self.groups.iter().filter(|(_, g)| g.expires <= now).map(|(id, _)| *id).collect();
        for id in dead {
            self.forget(id);
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.tokens.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approval(request: &str, allow: bool) -> Action {
        Action::Approval { request: request.into(), allow }
    }

    #[test]
    fn a_button_is_a_random_token_that_works_once_in_its_own_chat_under_its_own_message() {
        let mut b = Buttons::default();
        let t0 = Instant::now();
        let (kb, group) = b.mint(42, CARD_TTL, t0, vec![vec![("Allow once".into(), approval("r1", true)), ("Deny".into(), approval("r1", false))]]);
        let (allow, deny) = (kb.0[0][0].callback_data.clone(), kb.0[0][1].callback_data.clone());
        assert!(allow.len() <= 64 && shaped(&allow) && shaped(&deny) && allow != deny, "{allow} {deny}");
        assert!(!allow.contains("r1"), "nothing in a button is data");
        // Not sent yet: no message to press under.
        assert_eq!(b.take(&allow, 42, 100, t0), Err(Refusal::Elsewhere));
        b.attach(group, 100);
        // Another chat, another message: nothing happens, and the button still works for the right one.
        assert_eq!(b.take(&allow, 43, 100, t0), Err(Refusal::Elsewhere));
        assert_eq!(b.take(&allow, 42, 101, t0), Err(Refusal::Elsewhere));
        assert_eq!(b.take(&allow, 42, 100, t0), Ok(approval("r1", true)));
        // Single use, and the other button of the message went with it.
        assert_eq!(b.take(&allow, 42, 100, t0), Err(Refusal::Unknown));
        assert_eq!(b.take(&deny, 42, 100, t0), Err(Refusal::Unknown));
        assert_eq!(b.len(), 0);
    }

    #[test]
    fn an_invented_or_old_token_does_nothing() {
        let mut b = Buttons::default();
        let t0 = Instant::now();
        let (kb, group) = b.mint(42, CARD_TTL, t0, vec![vec![("Go".into(), Action::Ack { alert: "a".into() })]]);
        b.attach(group, 5);
        for invented in ["", "t:", "t:00000000000000000000", "a:r1:allow", "ack:a", "t:zzzzzzzzzzzzzzzzzzzz", &format!("{}x", kb.0[0][0].callback_data), "t:ABCDEF0123456789ABCD"] {
            assert_eq!(b.take(invented, 42, 5, t0), Err(Refusal::Unknown), "{invented:?}");
        }
        // Expired: after its time, and then gone.
        let data = kb.0[0][0].callback_data.clone();
        assert_eq!(b.take(&data, 42, 5, t0 + CARD_TTL), Err(Refusal::Expired));
        assert_eq!(b.take(&data, 42, 5, t0), Err(Refusal::Unknown));
        // A restart (or an unpair) forgets everything.
        let (kb, group) = b.mint(42, CARD_TTL, t0, vec![vec![("Go".into(), Action::Ack { alert: "a".into() })]]);
        b.attach(group, 6);
        b.forget_all();
        assert_eq!(b.take(&kb.0[0][0].callback_data, 42, 6, t0), Err(Refusal::Unknown));
    }

    #[test]
    fn the_oldest_keyboards_go_first_when_too_many_are_kept() {
        let mut b = Buttons::default();
        let t0 = Instant::now();
        let mut first = None;
        for i in 0..(MAX_GROUPS + 3) {
            let (kb, g) = b.mint(1, CARD_TTL, t0 + Duration::from_secs(i as u64), vec![vec![("x".into(), Action::Ack { alert: i.to_string() })]]);
            b.attach(g, i as i64);
            first.get_or_insert((kb.0[0][0].callback_data.clone(), 0));
        }
        assert!(b.len() <= MAX_GROUPS);
        let (data, message) = first.unwrap();
        assert_eq!(b.take(&data, 1, message, t0), Err(Refusal::Unknown));
    }
}
