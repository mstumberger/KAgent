use super::*;
use crate::protocol::ToolCall;

#[test]
fn the_unfinished_word_is_held_back() {
    assert_eq!(finished_words("the key is sk-12"), "the key is");
    assert_eq!(finished_words("word"), "");
    assert_eq!(finished_words(&"\u{17e}".repeat(600)).len(), 1_200 - HOLD_BACK, "a long text without spaces goes on");
}

#[test]
fn only_the_last_calls_without_a_result_still_run() {
    let call = |id: &str| ToolCall { id: id.into(), name: "shell".into(), input: json!({}) };
    let (old, now) = (call("old"), call("now"));
    let mut m = vec![Message::assistant("", vec![old.clone()]), Message::tool_result(&old, NO_RESULT, true), Message::assistant("", vec![now.clone()]), Message::tool_result(&now, NO_RESULT, true)];
    say_still_running(&mut m);
    assert_eq!((m[1].content.as_str(), m[1].is_error), (NO_RESULT, true));
    assert_eq!((m[3].content.as_str(), m[3].is_error), (RUNNING_CALL, false));
}
