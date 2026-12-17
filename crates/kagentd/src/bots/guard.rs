//! The owner check (bots.md section 10), pure: who sent an update, and from which chat, whatever its type. The bot
//! looks at this before it does anything else with an update.

use super::settings::Pairing;
use super::telegram_api::{Message, Update};

/// The sender and the place of an update.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subject {
    /// The update's type as Telegram names it (`message`, `edited_message`, `callback_query`, `inline_query`, ...).
    pub kind: String,
    /// The numeric id of the account that sent it.
    pub user: Option<i64>,
    pub user_is_bot: bool,
    pub chat: Option<i64>,
    /// `private`, `group`, `supergroup`, `channel`; empty when the update names none.
    pub chat_kind: String,
    /// A message sent through another bot.
    pub via_bot: bool,
}

impl Subject {
    /// A group, supergroup or channel.
    pub fn in_a_group(&self) -> bool {
        matches!(self.chat_kind.as_str(), "group" | "supergroup" | "channel")
    }
}

fn of_message(kind: &str, m: &Message) -> Subject {
    Subject {
        kind: kind.into(),
        user: m.from.as_ref().map(|u| u.id),
        user_is_bot: m.from.as_ref().is_some_and(|u| u.is_bot),
        chat: Some(m.chat.id),
        chat_kind: m.chat.kind.clone(),
        via_bot: m.via_bot.is_some(),
    }
}

/// Who sent `update` and where, for any type: the ones the bot uses have fields, the others are read from the JSON
/// they carry (`from` and `chat` of the first object).
pub fn subject(update: &Update) -> Subject {
    if let Some(m) = &update.message {
        return of_message("message", m);
    }
    if let Some(m) = &update.edited_message {
        return of_message("edited_message", m);
    }
    if let Some(q) = &update.callback_query {
        let chat = q.message.as_ref();
        return Subject {
            kind: "callback_query".into(),
            user: q.from.as_ref().map(|u| u.id),
            user_is_bot: q.from.as_ref().is_some_and(|u| u.is_bot),
            chat: chat.map(|m| m.chat.id),
            chat_kind: chat.map(|m| m.chat.kind.clone()).unwrap_or_default(),
            via_bot: false,
        };
    }
    if let Some(c) = &update.my_chat_member {
        return Subject {
            kind: "my_chat_member".into(),
            user: c.from.as_ref().map(|u| u.id),
            user_is_bot: c.from.as_ref().is_some_and(|u| u.is_bot),
            chat: Some(c.chat.id),
            chat_kind: c.chat.kind.clone(),
            via_bot: false,
        };
    }
    for (kind, value) in &update.other {
        let Some(object) = value.as_object() else { continue };
        let from = object.get("from");
        let chat = object.get("chat");
        return Subject {
            kind: kind.clone(),
            user: from.and_then(|f| f.get("id")).and_then(|i| i.as_i64()),
            user_is_bot: from.and_then(|f| f.get("is_bot")).and_then(|b| b.as_bool()).unwrap_or(false),
            chat: chat.and_then(|c| c.get("id")).and_then(|i| i.as_i64()),
            chat_kind: chat.and_then(|c| c.get("type")).and_then(|t| t.as_str()).unwrap_or_default().to_string(),
            via_bot: object.contains_key("via_bot"),
        };
    }
    Subject { kind: "unknown".into(), ..Default::default() }
}

/// What the owner check says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vet {
    /// The owner, in his private chat with the bot.
    Owner,
    /// The owner's account, but not his private chat (a group, a channel): refused, not counted as a stranger.
    OwnerElsewhere,
    /// Anyone else.
    Stranger,
}

/// The owner is the paired user, and only in the paired private chat. A pairing without a user id is nobody's.
pub fn vet(owner: &Pairing, s: &Subject) -> Vet {
    if owner.user_id == 0 || s.user != Some(owner.user_id) || s.user_is_bot {
        return Vet::Stranger;
    }
    if s.chat == Some(owner.chat_id) && s.chat_kind == "private" {
        Vet::Owner
    } else {
        Vet::OwnerElsewhere
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn owner() -> Pairing {
        Pairing { bot_username: "b".into(), chat_id: 7, user_id: 7, first_name: "Marko".into(), paired_at: String::new() }
    }

    fn update(v: serde_json::Value) -> Update {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn the_sender_is_read_from_every_kind_of_update() {
        let kinds = [
            ("message", json!({"update_id": 1, "message": {"message_id": 1, "from": {"id": 9}, "chat": {"id": 9, "type": "private"}, "text": "x"}})),
            ("edited_message", json!({"update_id": 1, "edited_message": {"message_id": 1, "from": {"id": 9}, "chat": {"id": 9, "type": "private"}}})),
            ("callback_query", json!({"update_id": 1, "callback_query": {"id": "c", "from": {"id": 9}, "message": {"message_id": 1, "chat": {"id": 9, "type": "private"}}, "data": "t:1"}})),
            ("my_chat_member", json!({"update_id": 1, "my_chat_member": {"chat": {"id": 9, "type": "private"}, "from": {"id": 9}}})),
            ("inline_query", json!({"update_id": 1, "inline_query": {"id": "q", "from": {"id": 9}, "query": "x", "offset": ""}})),
            ("channel_post", json!({"update_id": 1, "channel_post": {"message_id": 1, "chat": {"id": 9, "type": "private"}}})),
        ];
        for (kind, json) in kinds {
            let s = subject(&update(json));
            assert_eq!(s.kind, kind);
            assert!(s.chat == Some(9) || kind == "inline_query", "{kind}");
            assert!(s.user == Some(9) || kind == "channel_post", "{kind}: {s:?}");
        }
        assert_eq!(subject(&update(json!({"update_id": 1}))).kind, "unknown");
    }

    #[test]
    fn only_the_owner_in_his_private_chat_passes() {
        let mine = |user, chat, kind: &str| Subject { kind: "message".into(), user, chat, chat_kind: kind.into(), ..Default::default() };
        assert_eq!(vet(&owner(), &mine(Some(7), Some(7), "private")), Vet::Owner);
        assert_eq!(vet(&owner(), &mine(Some(8), Some(7), "private")), Vet::Stranger, "another user in the owner's chat");
        assert_eq!(vet(&owner(), &mine(Some(8), Some(8), "private")), Vet::Stranger);
        assert_eq!(vet(&owner(), &mine(None, Some(7), "private")), Vet::Stranger, "no sender");
        assert_eq!(vet(&owner(), &mine(Some(7), Some(-100), "supergroup")), Vet::OwnerElsewhere, "the owner in a group");
        assert_eq!(vet(&owner(), &mine(Some(7), Some(7), "")), Vet::OwnerElsewhere, "a chat of no known type is not private");
        assert_eq!(vet(&owner(), &mine(Some(7), None, "")), Vet::OwnerElsewhere);
        let mut legacy = owner();
        legacy.user_id = 0;
        assert_eq!(vet(&legacy, &mine(Some(0), Some(7), "private")), Vet::Stranger, "a pairing without a user id serves nobody");
        let bot = Subject { user_is_bot: true, ..mine(Some(7), Some(7), "private") };
        assert_eq!(vet(&owner(), &bot), Vet::Stranger);
    }
}
