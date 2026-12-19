//! What an action did (home-assistant.md section 5.2): the state read after the call against what the command asks for. Home Assistant
//! answers 200 also when nothing changed (a wrong alarm code fails silently), so only the state read again says what happened.

use serde_json::{Map, Value};

use super::table::{transitional, Action, Expect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// A documented state of a change under way.
    Changing,
    /// The command asks for no particular state.
    Unknown,
    /// Not what was asked, and not under way: a silent failure.
    NotDone,
}

fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() < 0.011,
        _ => a == b,
    }
}

pub fn judge(action: &Action, data: &Map<String, Value>, before: &Value, after: &Value) -> Outcome {
    let state = after["state"].as_str().unwrap_or("");
    let wanted = match action.expect {
        Expect::Nothing => return Outcome::Unknown,
        Expect::State(s) => state == s,
        Expect::Flip => match before["state"].as_str() {
            Some("on") => state == "off",
            Some("off") => state == "on",
            _ => return Outcome::Unknown,
        },
        Expect::Attr(attr, param) => match data.get(param) {
            Some(v) => same(&after["attributes"][attr], v),
            None => return Outcome::Unknown,
        },
        Expect::StateIsParam(param) => data.get(param).and_then(Value::as_str).is_some_and(|p| p == state),
        Expect::Changed => after["state"] != before["state"],
    };
    if wanted {
        Outcome::Done
    } else if transitional(state) {
        Outcome::Changing
    } else {
        Outcome::NotDone
    }
}

#[cfg(test)]
mod tests {
    use super::super::table::find;
    use super::*;
    use serde_json::json;

    fn st(state: &str, attrs: Value) -> Value {
        json!({"entity_id": "x.y", "state": state, "attributes": attrs})
    }

    #[test]
    fn the_state_after_decides() {
        let none = Map::new();
        let lock = find("lock", "lock").unwrap();
        assert_eq!(judge(lock, &none, &st("unlocked", json!({})), &st("locked", json!({}))), Outcome::Done);
        assert_eq!(judge(lock, &none, &st("unlocked", json!({})), &st("locking", json!({}))), Outcome::Changing);
        assert_eq!(judge(lock, &none, &st("unlocked", json!({})), &st("unlocked", json!({}))), Outcome::NotDone, "a silent failure");
        let arm = find("alarm_control_panel", "arm_away").unwrap();
        assert_eq!(judge(arm, &none, &st("disarmed", json!({})), &st("disarmed", json!({}))), Outcome::NotDone, "a wrong code fails silently");
        assert_eq!(judge(arm, &none, &st("disarmed", json!({})), &st("arming", json!({}))), Outcome::Changing);
        let toggle = find("switch", "toggle").unwrap();
        assert_eq!(judge(toggle, &none, &st("on", json!({})), &st("off", json!({}))), Outcome::Done);
        assert_eq!(judge(toggle, &none, &st("on", json!({})), &st("on", json!({}))), Outcome::NotDone);
        assert_eq!(judge(toggle, &none, &st("unavailable", json!({})), &st("unavailable", json!({}))), Outcome::Unknown);
        let temp = find("climate", "set_temperature").unwrap();
        let mut data = Map::new();
        data.insert("temperature".into(), json!(21.5));
        assert_eq!(judge(temp, &data, &st("heat", json!({"temperature": 19})), &st("heat", json!({"temperature": 21.5}))), Outcome::Done);
        assert_eq!(judge(temp, &data, &st("heat", json!({"temperature": 19})), &st("heat", json!({"temperature": 19}))), Outcome::NotDone);
        let press = find("button", "press").unwrap();
        assert_eq!(judge(press, &none, &st("2026-01-01", json!({})), &st("2026-12-19", json!({}))), Outcome::Done);
        assert_eq!(judge(find("scene", "turn_on").unwrap(), &none, &st("x", json!({})), &st("x", json!({}))), Outcome::Unknown);
    }
}
