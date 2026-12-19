//! How a device is named on the card of an action (home-assistant.md section 6.1), and how an action is told apart from another.

use serde_json::Value;

use super::client::{entity_ok, HaError};

use super::table::{self, Plan};

/// The longest device name on a card (section 6.1).
const NAME_ON_CARD: usize = 40;

/// A domain in KAgent's own words, said before any name a device gives itself.
pub fn kind_words(domain: &str) -> &'static str {
    match domain {
        "light" => "light",
        "switch" => "switch",
        "fan" => "fan",
        "input_boolean" => "helper switch",
        "cover" => "cover",
        "climate" => "thermostat",
        "media_player" => "media player",
        "scene" => "scene",
        "script" => "script",
        "button" => "button",
        "vacuum" => "vacuum",
        "lock" => "lock",
        "alarm_control_panel" => "alarm panel",
        "valve" => "valve",
        "siren" => "siren",
        _ => "device",
    }
}

/// One action as its cards and its call both see it: the command, the devices in order and the data.
pub fn fingerprint(plan: &Plan) -> String {
    let ids: Vec<&str> = plan.targets.iter().map(|(id, _)| id.as_str()).collect();
    format!("{} {} {}", plan.command, ids.join(";"), Value::Object(plan.data.clone()))
}

/// A device on the card: the kind in KAgent's words and the id first, then the name the device gives itself, without the marks that
/// could make it look like another device, cut at `NAME_ON_CARD`, so a name cannot dress up the card. Read aloud as it is.
pub fn label(id: &str, name: Option<&str>) -> String {
    let head = format!("the {} {id}", kind_words(table::domain_of(id)));
    let plain: String = name.unwrap_or("").chars().filter(|c| !matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | '`' | ',' | ';')).collect();
    let plain: String = plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_ON_CARD).collect();
    if plain.trim().is_empty() { head } else { format!("{head} named \"{}\"", plain.trim()) }
}

/// The device class of a state, cleaned; empty when it has none.
pub fn class_of(state: &Value) -> String {
    state["attributes"]["device_class"].as_str().map(|c| crate::net::guard::clean::line(c, 40)).unwrap_or_default()
}

pub fn ids_of(input: &Value) -> Result<Vec<String>, HaError> {
    let list = input.get("entity_ids").and_then(Value::as_array).filter(|l| !l.is_empty()).ok_or(HaError::Invalid("give entity_ids: entity ids from `list`".into()))?;
    list.iter()
        .map(|v| v.as_str().filter(|s| entity_ok(s)).map(str::to_string).ok_or_else(|| HaError::Invalid(format!("'{}' is not an entity id (domain.object_id, lowercase)", crate::net::guard::clean::line(&v.to_string(), 80)))))
        .collect()
}
