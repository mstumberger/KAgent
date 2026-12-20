//! The FIXED table of actions (home-assistant.md section 5.1): the only domains, services and parameters KAgent ever sends. There is no
//! pass-through: a command the entity's domain does not have here, a parameter the command does not take, a wrong type or a value out of
//! range is refused before any request.

use serde_json::{Map, Value};

use super::client::entity_ok;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Int(i64, i64),
    Num(f64, f64),
    Rgb,
    Bool,
    OneOf(&'static [&'static str]),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Param {
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
}

/// What the entity should be afterwards (section 5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// None is known (stop, next track, a scene, a script).
    Nothing,
    State(&'static str),
    /// The opposite of `on`/`off` as it was before.
    Flip,
    /// The attribute equals the parameter of the same call.
    Attr(&'static str, &'static str),
    /// The state equals the parameter (`hvac_mode`).
    StateIsParam(&'static str),
    /// The state is new (a button's state is the time of its last press).
    Changed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Action {
    pub domain: &'static str,
    pub command: &'static str,
    pub service: &'static str,
    /// In plain words, for the card: "turn on", "unlock".
    pub words: &'static str,
    pub params: &'static [Param],
    pub expect: Expect,
}

const NONE: &[Param] = &[];
const LIGHT_ON: &[Param] = &[
    Param { name: "brightness_pct", kind: Kind::Int(0, 100), required: false },
    // No range is documented: KAgent's own, wide enough for every lamp sold.
    Param { name: "color_temp_kelvin", kind: Kind::Int(1000, 12000), required: false },
    Param { name: "rgb_color", kind: Kind::Rgb, required: false },
];
const POSITION: &[Param] = &[Param { name: "position", kind: Kind::Int(0, 100), required: true }];
/// The table takes 5 to 95, what a room can be in either unit; the unit of this Home Assistant narrows it before the card and again before
/// the call (`unit_refusal`).
const TEMPERATURE: &[Param] = &[Param { name: "temperature", kind: Kind::Num(5.0, 95.0), required: true }];
pub const HVAC_MODES: &[&str] = &["off", "heat", "cool", "heat_cool", "auto", "dry", "fan_only"];
const HVAC: &[Param] = &[Param { name: "hvac_mode", kind: Kind::OneOf(HVAC_MODES), required: true }];
const VOLUME: &[Param] = &[Param { name: "volume_level", kind: Kind::Num(0.0, 1.0), required: true }];
const MUTE: &[Param] = &[Param { name: "is_volume_muted", kind: Kind::Bool, required: true }];

macro_rules! a {
    ($d:literal, $c:literal, $s:literal, $w:literal, $p:expr, $e:expr) => {
        Action { domain: $d, command: $c, service: $s, words: $w, params: $p, expect: $e }
    };
}

use Expect::*;

pub const TABLE: &[Action] = &[
    a!("light", "turn_on", "turn_on", "turn on", LIGHT_ON, State("on")),
    a!("light", "turn_off", "turn_off", "turn off", NONE, State("off")),
    a!("light", "toggle", "toggle", "toggle", NONE, Flip),
    a!("switch", "turn_on", "turn_on", "turn on", NONE, State("on")),
    a!("switch", "turn_off", "turn_off", "turn off", NONE, State("off")),
    a!("switch", "toggle", "toggle", "toggle", NONE, Flip),
    a!("fan", "turn_on", "turn_on", "turn on", NONE, State("on")),
    a!("fan", "turn_off", "turn_off", "turn off", NONE, State("off")),
    a!("fan", "toggle", "toggle", "toggle", NONE, Flip),
    a!("input_boolean", "turn_on", "turn_on", "turn on", NONE, State("on")),
    a!("input_boolean", "turn_off", "turn_off", "turn off", NONE, State("off")),
    a!("input_boolean", "toggle", "toggle", "toggle", NONE, Flip),
    a!("cover", "open", "open_cover", "open", NONE, State("open")),
    a!("cover", "close", "close_cover", "close", NONE, State("closed")),
    a!("cover", "stop", "stop_cover", "stop", NONE, Nothing),
    a!("cover", "set_position", "set_cover_position", "set the position of", POSITION, Attr("current_position", "position")),
    a!("climate", "set_temperature", "set_temperature", "set the temperature of", TEMPERATURE, Attr("temperature", "temperature")),
    a!("climate", "set_hvac_mode", "set_hvac_mode", "set the mode of", HVAC, StateIsParam("hvac_mode")),
    a!("media_player", "play", "media_play", "play", NONE, State("playing")),
    a!("media_player", "pause", "media_pause", "pause", NONE, State("paused")),
    a!("media_player", "stop", "media_stop", "stop", NONE, Nothing),
    a!("media_player", "next", "media_next_track", "skip to the next track on", NONE, Nothing),
    a!("media_player", "previous", "media_previous_track", "go back a track on", NONE, Nothing),
    a!("media_player", "volume_set", "volume_set", "set the volume of", VOLUME, Attr("volume_level", "volume_level")),
    a!("media_player", "volume_mute", "volume_mute", "mute or unmute", MUTE, Attr("is_volume_muted", "is_volume_muted")),
    a!("media_player", "volume_up", "volume_up", "turn up the volume of", NONE, Nothing),
    a!("media_player", "volume_down", "volume_down", "turn down the volume of", NONE, Nothing),
    a!("scene", "turn_on", "turn_on", "activate the scene", NONE, Nothing),
    a!("script", "turn_on", "turn_on", "run the script", NONE, Nothing),
    a!("button", "press", "press", "press", NONE, Changed),
    a!("vacuum", "start", "start", "start", NONE, State("cleaning")),
    a!("vacuum", "stop", "stop", "stop", NONE, Nothing),
    a!("vacuum", "return_to_base", "return_to_base", "send back to its base", NONE, State("docked")),
    a!("lock", "lock", "lock", "lock", NONE, State("locked")),
    a!("lock", "unlock", "unlock", "unlock", NONE, State("unlocked")),
    a!("alarm_control_panel", "arm_home", "alarm_arm_home", "arm (home)", NONE, State("armed_home")),
    a!("alarm_control_panel", "arm_away", "alarm_arm_away", "arm (away)", NONE, State("armed_away")),
    a!("alarm_control_panel", "arm_night", "alarm_arm_night", "arm (night)", NONE, State("armed_night")),
    a!("alarm_control_panel", "disarm", "alarm_disarm", "disarm", NONE, State("disarmed")),
    a!("valve", "open", "open_valve", "open", NONE, State("open")),
    a!("valve", "close", "close_valve", "close", NONE, State("closed")),
    a!("siren", "turn_on", "turn_on", "turn on", NONE, State("on")),
    a!("siren", "turn_off", "turn_off", "turn off", NONE, State("off")),
];

/// Every command name of the table, for the schema.
pub fn commands() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for a in TABLE {
        if !out.contains(&a.command) {
            out.push(a.command);
        }
    }
    out
}

/// Every parameter name of the table.
pub fn param_names() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for a in TABLE {
        for p in a.params {
            if !out.contains(&p.name) {
                out.push(p.name);
            }
        }
    }
    out
}

pub fn domains() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for a in TABLE {
        if !out.contains(&a.domain) {
            out.push(a.domain);
        }
    }
    out
}

pub fn find(domain: &str, command: &str) -> Option<&'static Action> {
    TABLE.iter().find(|a| a.domain == domain && a.command == command)
}

/// The domain of an id that passed `entity_ok`.
pub fn domain_of(id: &str) -> &str {
    id.split_once('.').map_or("", |(d, _)| d)
}

/// One action, checked: per entity its table row, and the data of the call (the parameters given, checked by type and range).
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub command: String,
    pub targets: Vec<(String, &'static Action)>,
    pub data: Map<String, Value>,
}

/// The input of an `act`, checked against the table; `max` is `home.maxEntities`. Pure: nothing is asked of Home Assistant.
pub fn check(input: &Value, max: u32) -> Result<Plan, String> {
    let command = input.get("command").and_then(Value::as_str).ok_or("give command: one of the actions of the table (turn_on, turn_off, open, lock...)")?;
    let ids = input.get("entity_ids").and_then(Value::as_array).ok_or("give entity_ids: a list of entity ids from `list`")?;
    if ids.is_empty() {
        return Err("give entity_ids: at least one entity id from `list`".into());
    }
    if ids.len() > max as usize {
        return Err(format!("at most {max} entities in one action (Settings -> Home Assistant); this asked for {}: split it, so the owner sees each list", ids.len()));
    }
    let mut targets = Vec::new();
    for id in ids {
        let id = id.as_str().filter(|s| entity_ok(s)).ok_or_else(|| format!("'{}' is not an entity id (domain.object_id, lowercase): take the ids from `list`", crate::net::guard::clean::line(&id.to_string(), 80)))?;
        if targets.iter().any(|(t, _): &(String, _)| t == id) {
            return Err(format!("{id} is named twice"));
        }
        let domain = domain_of(id);
        let action = find(domain, command).ok_or_else(|| match TABLE.iter().filter(|a| a.domain == domain).map(|a| a.command).collect::<Vec<_>>() {
            have if have.is_empty() => format!("{domain} is not a domain KAgent controls; it can control {}", domains().join(", ")),
            have => format!("{command} is not an action of {domain}; it has {}", have.join(", ")),
        })?;
        targets.push((id.to_string(), action));
    }
    // The parameters: each must be taken by every target's action, and each target's required ones must be there.
    let mut data = Map::new();
    let known = param_names();
    if let Some(obj) = input.as_object() {
        for (k, v) in obj {
            if matches!(k.as_str(), "action" | "command" | "entity_ids") || v.is_null() {
                continue;
            }
            if !known.contains(&k.as_str()) {
                return Err(format!("{k} is not a parameter of any action"));
            }
            for (id, a) in &targets {
                let p = a.params.iter().find(|p| p.name == k).ok_or_else(|| format!("{command} of {} does not take {k} ({id})", a.domain))?;
                data.insert(k.clone(), checked(p, v)?);
            }
        }
    }
    for (id, a) in &targets {
        if let Some(p) = a.params.iter().find(|p| p.required && !data.contains_key(p.name)) {
            return Err(format!("{command} of {} needs {} ({id})", a.domain, p.name));
        }
    }
    Ok(Plan { command: command.to_string(), targets, data })
}

fn checked(p: &Param, v: &Value) -> Result<Value, String> {
    let range = |lo: String, hi: String| format!("{} is a number from {lo} to {hi}", p.name);
    match p.kind {
        Kind::Int(lo, hi) => match v.as_i64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)) {
            Some(n) if (lo..=hi).contains(&n) => Ok(Value::from(n)),
            _ => Err(format!("{} (a whole number)", range(lo.to_string(), hi.to_string()))),
        },
        Kind::Num(lo, hi) => match v.as_f64() {
            Some(n) if n.is_finite() && (lo..=hi).contains(&n) => Ok(Value::from(n)),
            _ => Err(range(lo.to_string(), hi.to_string())),
        },
        Kind::Bool => v.as_bool().map(Value::Bool).ok_or_else(|| format!("{} is true or false", p.name)),
        Kind::OneOf(list) => match v.as_str() {
            Some(s) if list.contains(&s) => Ok(Value::String(s.into())),
            _ => Err(format!("{} is one of {}", p.name, list.join(", "))),
        },
        Kind::Rgb => match v.as_array() {
            Some(a) if a.len() == 3 && a.iter().all(|c| c.as_i64().is_some_and(|n| (0..=255).contains(&n))) => Ok(Value::Array(a.clone())),
            _ => Err(format!("{} is three whole numbers from 0 to 255, like [255, 120, 0]", p.name)),
        },
    }
}

/// The classes of a cover that only move light or air (section 6.2): every other cover is sensitive.
pub const HARMLESS_COVERS: [&str; 6] = ["blind", "curtain", "shade", "shutter", "awning", "damper"];

/// Sensitive (section 6.2): a lock, an alarm, a valve, a siren, a scene or a script, or a cover whose class is not on `HARMLESS_COVERS`:
/// a garage, a door, a gate, a window, a class KAgent does not know, none (template and relay garage doors often have none) or one that
/// could not be read (`class` is `None`).
pub fn sensitive(id: &str, class: Option<&str>) -> bool {
    match domain_of(id) {
        "lock" | "alarm_control_panel" | "valve" | "siren" | "scene" | "script" => true,
        "cover" => class.is_none_or(|c| !HARMLESS_COVERS.contains(&c)),
        _ => false,
    }
}

/// The documented states of a change under way (section 5.2).
pub fn transitional(state: &str) -> bool {
    matches!(state, "opening" | "closing" | "locking" | "unlocking" | "arming" | "pending" | "disarming" | "returning")
}

/// A room's temperature in the unit Home Assistant gives (`unit_system.temperature` of `/api/config`): `°C` 5 to 35, `°F` 41 to 95 (KAgent's
/// choice, no range is documented). `None` for a unit KAgent does not know.
pub fn temperature_range(unit: &str) -> Option<(f64, f64)> {
    match unit {
        "°C" => Some((5.0, 35.0)),
        "°F" => Some((41.0, 95.0)),
        _ => None,
    }
}

/// Why a `set_temperature` is refused in this Home Assistant's unit (home-assistant.md section 5.1): out of the range of its unit, a unit
/// KAgent does not know, or a config that cannot be read. `None` for every other action, and for a temperature in range.
pub async fn unit_refusal(c: &super::client::Client, plan: &Plan) -> Option<String> {
    let t = plan.data.get("temperature").and_then(Value::as_f64)?;
    let config = match c.config().await {
        Ok(v) => v,
        Err(e) => return Some(format!("{}\nnot executed: the unit of the temperature could not be read from Home Assistant: {e}. Nothing was sent.", super::text::FENCE)),
    };
    let unit = config["unit_system"]["temperature"].as_str().unwrap_or("");
    match temperature_range(unit) {
        None => Some(format!("{}\nnot executed: this Home Assistant gives temperatures in '{}', a unit KAgent does not know (it knows °C and °F). Nothing was sent; tell the owner.", super::text::FENCE, crate::net::guard::clean::line(unit, 20))),
        Some((lo, hi)) if !(lo..=hi).contains(&t) => Some(format!("not executed: temperature is a number from {lo} to {hi} in {unit}, the unit of this Home Assistant. Nothing was sent to Home Assistant.")),
        Some(_) => None,
    }
}
