//! What a phone signs, as the tool says it.

use super::*;

/// remote.md section 9.2: a key that needs a Step-up on `PUT /api/settings` needs it by the tool, and every other one does not.
#[test]
fn a_change_that_a_phone_signs_on_the_route_is_marked_in_the_tool() {
    let t = tool(&host());
    let widens = |changes: Value| t.assess(&json!({"action": "set", "changes": changes})).widens;
    for changes in [json!({"memory.embeddingModel": "a::b"}), json!({"desktop.projectRoots": ["/"]}), json!({"skills.disabled": []}), json!({"voice.volume": 60, "skills.disabled": []})] {
        assert!(widens(changes.clone()), "{changes}");
    }
    for changes in [json!({"voice.volume": 60}), json!({"desktop.editor": "kate"}), json!({"chatModel": "a::b"})] {
        assert!(!widens(changes.clone()), "{changes}");
    }
    assert!(!t.assess(&json!({"action": "get"})).widens);
}
