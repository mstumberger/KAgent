//! Tests of the settings sections, moved from sections.rs.

use super::*;
use crate::settings::DEFAULT_TOOL_GROUPS;

#[test]
fn a_typo_is_rejected_with_the_suggestion() {
    let mut s = Settings::defaults();
    // Scenario S17 item 5.
    let err = s.patch(serde_json::json!({"voice": {"bran": "routed"}})).unwrap_err();
    assert_eq!(err, "unknown key \"voice.bran\" (did you mean \"brain\"?)");
    assert!(s.patch(serde_json::json!({"voice": {"pausemedia": false}})).unwrap_err().contains("pauseMedia"), "case does not hide a typo");
    assert!(!s.extra.contains_key("voice"), "a rejected patch leaves nothing behind");
}

#[test]
fn a_known_key_is_not_a_typo_and_a_recased_one_is() {
    let mut s = Settings::defaults();
    s.patch(serde_json::json!({"voice": {"brain": "live", "pauseMedia": false}})).unwrap();
    assert_eq!(s.section::<VoiceSection>("voice").unwrap().brain, VoiceBrain::Live);
    let err = s.patch(serde_json::json!({"voice": {"PauseMedia": true}})).unwrap_err();
    assert_eq!(err, "unknown key \"voice.PauseMedia\" (did you mean \"pauseMedia\"?)", "keys are case-sensitive");
}

#[test]
fn a_far_unknown_key_is_kept_and_its_siblings_still_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut s = Settings::defaults();
    s.patch(serde_json::json!({"voice": {"orbTheme": "kitt", "pauseMedia": false}, "browser": {"port": 9222}})).unwrap();
    s.save(&path).unwrap();
    let s = Settings::load(&path).unwrap();
    assert_eq!(s.extra["voice"]["orbTheme"], "kitt", "written back unchanged");
    assert!(!s.voice_pauses_media(), "the known sibling is read");
    assert_eq!(s.browser_config(), (9222, String::new()));
}

#[test]
fn sections_have_defaults_for_missing_fields() {
    let s = Settings::defaults();
    assert_eq!(s.section::<BrowserSection>("browser").unwrap(), BrowserSection::default());
    assert_eq!(s.section::<VoiceSection>("voice").unwrap(), VoiceSection::default());
    let mut partial = Settings::defaults();
    partial.patch(serde_json::json!({"tasks": {"timeoutMin": 5}, "browser": {"port": 9222}})).unwrap();
    let t = partial.section::<TasksSection>("tasks").unwrap();
    assert_eq!((t.on_approval, t.deliver, t.timeout_min, t.max_concurrent), (TaskApproval::Deny, vec!["desktop".to_string(), "session".to_string()], 5, 2), "a missing field takes the default");
    assert_eq!(partial.browser_config(), (9222, String::new()));
    // A port below 1024 is not used; the default is.
    partial.patch(serde_json::json!({"browser": {"port": 80}})).unwrap();
    assert_eq!(partial.browser_config().0, 9333);
}

#[test]
fn invalid_sections_are_rejected_on_patch_and_on_load() {
    let mut s = Settings::defaults();
    for patch in [
        serde_json::json!({"voice": {"brain": "thinking"}}),
        serde_json::json!({"browser": 9333}),
        serde_json::json!({"tasks": {"timeoutMin": "soon"}}),
        serde_json::json!({"tasks": {"onApproval": "ignore"}}),
    ] {
        assert!(s.patch(patch.clone()).is_err(), "{patch} must be rejected");
    }
    assert_eq!(s, Settings::defaults(), "nothing of the rejected patches was applied");

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, serde_json::json!({"browser": {"binray": "brave"}}).to_string()).unwrap();
    let err = Settings::load(&path).unwrap_err().to_string();
    assert!(err.contains("unknown key \"browser.binray\" (did you mean \"binary\"?)"), "{err}");
}

#[test]
fn skills_section_has_defaults_and_a_budget_range() {
    let mut s = Settings::defaults();
    let section = s.section::<SkillsSection>("skills").unwrap();
    assert!(section.disabled.is_empty() && section.index_budget_chars == 3000, "a missing section has the defaults");
    s.patch(serde_json::json!({"skills": {"disabled": ["slow-machine"]}})).unwrap();
    assert_eq!(s.skills_config(), SkillsSection { disabled: vec!["slow-machine".into()], index_budget_chars: 3000 }, "a missing field takes the default");
    for budget in [499u32, 20001, 0] {
        assert_eq!(
            s.patch(serde_json::json!({"skills": {"indexBudgetChars": budget}})).unwrap_err().to_string(),
            "invalid settings.skills: indexBudgetChars must be between 500 and 20000"
        );
    }
    assert_eq!(s.skills_config().index_budget_chars, 3000, "a rejected patch changes nothing");
    s.patch(serde_json::json!({"skills": {"indexBudgetChars": 20000}})).unwrap();
    assert_eq!(s.skills_config().index_budget_chars, 20000);
    assert!(s.patch(serde_json::json!({"skills": {"disable": ["x"]}})).unwrap_err().contains("did you mean \"disabled\"?"));
    // An invalid range is refused on load as well, like every typed section.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, serde_json::json!({"skills": {"disabled": ["slow-machine"], "indexBudgetChars": 100}}).to_string()).unwrap();
    let err = Settings::load(&path).unwrap_err().to_string();
    assert!(err.contains("indexBudgetChars must be between 500 and 20000"), "{err}");
}

#[test]
fn the_three_switches_of_the_results_are_on_by_default_and_can_be_switched_off() {
    let mut s = Settings::defaults();
    let c = s.compaction_config();
    assert!(c.big_results_to_file && c.unchanged_reads && c.repeat_note, "context.md section 4.4: all three default on");
    s.patch(serde_json::json!({"compaction": {"bigResultsToFile": false, "unchangedReads": false, "repeatNote": false}})).unwrap();
    let c = s.compaction_config();
    assert!(!c.big_results_to_file && !c.unchanged_reads && !c.repeat_note);
    assert_eq!(c.threshold_pct, 80, "the other fields are as they were");
    assert!(s.patch(serde_json::json!({"compaction": {"repeatNotes": true}})).unwrap_err().contains("did you mean \"repeatNote\"?"));
}

#[test]
fn the_paid_line_and_the_restore_switch_have_defaults_a_range_and_fail_loudly() {
    let mut s = Settings::defaults();
    let c = s.compaction_config();
    assert_eq!((c.max_context_tokens_paid, c.restore_files), (100_000, true), "compaction.md sections 1 and 9");
    s.patch(serde_json::json!({"compaction": {"maxContextTokensPaid": 64_000, "restoreFiles": false}})).unwrap();
    let c = s.compaction_config();
    assert_eq!((c.max_context_tokens_paid, c.restore_files, c.max_context_tokens), (64_000, false, 200_000), "the other line stays");
    s.patch(serde_json::json!({"compaction": {"maxContextTokensPaid": 0}})).unwrap();
    assert_eq!(
        s.patch(serde_json::json!({"compaction": {"maxContextTokensPaid": 1000}})).unwrap_err().to_string(),
        "invalid settings.compaction: maxContextTokensPaid must be 0 (no cap) or between 32768 and 4000000"
    );
    assert!(s.patch(serde_json::json!({"compaction": {"restoreFile": true}})).unwrap_err().contains("did you mean \"restoreFiles\"?"));
}

#[test]
fn tools_declare_is_core_unless_all_is_set_and_a_wrong_value_is_refused() {
    use kagent_core::agent::declare::Declare;
    let mut s = Settings::defaults();
    assert_eq!(s.declare_mode(), Declare::Core, "a missing section is the default: core (agent-loop.md D.6)");
    s.patch(serde_json::json!({"tools": {"declare": "all"}})).unwrap();
    assert_eq!(s.declare_mode(), Declare::All);
    assert!(s.patch(serde_json::json!({"tools": {"declare": "some"}})).is_err());
    assert!(s.patch(serde_json::json!({"tools": {"declar": "core"}})).unwrap_err().contains("declare"), "a typo is named");
    assert_eq!(s.declare_mode(), Declare::All, "a refused patch changes nothing");
}

#[test]
fn compaction_section_has_defaults_and_a_threshold_range() {
    let mut s = Settings::defaults();
    assert_eq!(s.compaction_config(), CompactionSection { enabled: true, threshold_pct: 80, max_context_tokens: 200_000, ..Default::default() }, "a missing section has the defaults");
    s.patch(serde_json::json!({"compaction": {"enabled": false}})).unwrap();
    assert_eq!(s.compaction_config(), CompactionSection { enabled: false, threshold_pct: 80, max_context_tokens: 200_000, ..Default::default() }, "a missing field takes the default");
    // The cap of the soft line (context.md section 4.2): 0 or 32768..=4000000.
    for ok in [0u64, 32_768, 4_000_000] {
        s.patch(serde_json::json!({"compaction": {"maxContextTokens": ok}})).unwrap();
        assert_eq!(s.compaction_config().max_context_tokens, ok);
    }
    for bad in [1u64, 32_767, 4_000_001] {
        assert_eq!(
            s.patch(serde_json::json!({"compaction": {"maxContextTokens": bad}})).unwrap_err().to_string(),
            "invalid settings.compaction: maxContextTokens must be 0 (no cap) or between 32768 and 4000000"
        );
    }
    s.patch(serde_json::json!({"compaction": {"thresholdPct": 95}})).unwrap();
    assert_eq!(s.compaction_config().threshold_pct, 95, "the top end of the range is taken (50 is the other: 49 and 96 are refused below)");
    for pct in [49u8, 96, 0, 255] {
        assert_eq!(
            s.patch(serde_json::json!({"compaction": {"thresholdPct": pct}})).unwrap_err().to_string(),
            "invalid settings.compaction: thresholdPct must be between 50 and 95"
        );
    }
    assert_eq!(s.compaction_config().threshold_pct, 95, "a rejected patch changes nothing");
    assert!(s.patch(serde_json::json!({"compaction": {"enable": true}})).unwrap_err().contains("did you mean \"enabled\"?"));
    assert!(s.patch(serde_json::json!({"compaction": {"thresholdPct": "most"}})).is_err(), "a wrong type is rejected");
    // An invalid value is refused on load as well, like every typed section.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, serde_json::json!({"compaction": {"thresholdPct": 30}}).to_string()).unwrap();
    assert!(Settings::load(&path).unwrap_err().to_string().contains("thresholdPct must be between 50 and 95"), "refused on load");
}

#[test]
fn desktop_prefs() {
    let mut s = Settings::defaults();
    assert_eq!(s.desktop_prefs(), Default::default());
    s.patch(serde_json::json!({"desktop": {"editor": "VS Code", "projectRoots": ["~/SystemInterface", ""]}})).unwrap();
    assert_eq!(s.desktop_prefs().editor, "VS Code");
    assert_eq!(s.desktop_prefs().project_roots, vec!["~/SystemInterface"]);
    assert!(s.patch(serde_json::json!({"desktop": {"editor": "notepad"}})).is_err());
    assert_eq!(s.desktop_prefs().editor, "VS Code", "rejected patch not applied");
}

#[test]
fn every_default_group_is_a_known_group() {
    let known = crate::settings::known_groups();
    for g in DEFAULT_TOOL_GROUPS {
        assert!(known.contains(g), "{g} must be nameable in toolGroups");
    }
    assert!(known.contains(&"router"), "a group a tool belongs to");
}

#[test]
fn distances() {
    assert_eq!(edit_distance("bran", "brain"), 1);
    assert_eq!(edit_distance("kitten", "sitting"), 3);
    assert_eq!(edit_distance("", "ab"), 2);
    let fields = ["brain".to_string(), "toolGroups".to_string()];
    assert_eq!(closest("Brain", &fields), Some(&"brain".to_string()));
    assert_eq!(closest("tool_group", &fields), Some(&"toolGroups".to_string()));
    assert_eq!(closest("orbTheme", &fields), None, "far enough to be another key");
}
