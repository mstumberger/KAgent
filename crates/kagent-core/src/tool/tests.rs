//! Unit tests of the tool output helpers (moved from tool.rs).

use super::*;

    #[test]
    fn the_helpers_have_a_fixed_wording_and_a_kind() {
        let n = ToolOutput::not_done("the setting", "ask the owner");
        assert_eq!((n.content.as_str(), n.is_error, n.kind), ("not done: the setting. Next: ask the owner.", true, ResultKind::NotDone));
        let s = ToolOutput::shown("the settings page");
        assert_eq!((s.content.as_str(), s.is_error, s.kind), ("shown to the owner: the settings page. Nothing was changed.", false, ResultKind::Shown));
        let p = ToolOutput::partial("3 of 5 files", "2 files are read-only", "ask the owner");
        assert_eq!(
            (p.content.as_str(), p.is_error, p.kind),
            ("partly done: 3 of 5 files. Missing: 2 files are read-only. Next: ask the owner.", false, ResultKind::Partial)
        );
        // A trailing period is not doubled.
        assert_eq!(ToolOutput::not_done("it failed.", "retry. ").content, "not done: it failed. Next: retry.");
        assert_eq!((ToolOutput::ok("x").kind, ToolOutput::error("x").kind), (ResultKind::Ok, ResultKind::Error));
        let u = ToolOutput::unknown_outcome("the ticket \"Fix it\" (the call timed out)", "tickets list with text \"Fix it\"", "ik_0123456789ab");
        assert_eq!((u.content.as_str(), u.is_error, u.kind), ("outcome unknown: the ticket \"Fix it\" (the call timed out) may or may not have happened. Do not repeat it yet. Next: look it up with tickets list with text \"Fix it\". Idempotency key: ik_0123456789ab.", true, ResultKind::UnknownOutcome));
        let i = ToolOutput::incomplete("12 events of 2 calendars", "the pages of \"Work\" after the 10th", "narrow the range");
        assert_eq!((i.content.as_str(), i.is_error, i.kind), ("incomplete: 12 events of 2 calendars. Not read: the pages of \"Work\" after the 10th. This is not \"none found\". Next: narrow the range.", false, ResultKind::Incomplete));
    }
