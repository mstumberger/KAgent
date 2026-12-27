//! Who may answer a card of another origin by voice, per voice engine (voice.md section 12, amendment 2026-12-16). One function for
//! both engines: live voice keeps its rules (strong for root and destructive), pipeline voice has its own column: root, privileged,
//! destructive and network guard cards only a click answers, an outside agent's card needs the strong word, and a "not" makes any
//! answer a no. In `full` both engines take any plain yes for every card (`full_yes.rs`, the owner's decision of 2026-12-16).

use kagent_core::permission::{is_guard, ApprovalRequest};

use super::approve::{classify_for, words, Answer, NOT};

/// The voice engine of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Live,
    Pipeline,
}

/// How a card of another origin may be answered by voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    /// "yes" or "no".
    Plain,
    /// Only the closed STRONG list ("approve", "confirm", "potrdi") is a yes.
    Strong,
    /// No spoken word answers it: it is said, and answered on the screen.
    Click,
    /// The mode is `full`: any plain yes, a not or a no is a no, a question is no answer (`full_yes::classify_full`).
    Full,
}

/// The rule for `card` in a session of `engine`; `full`: the permission mode at this moment.
pub fn voice_of(engine: Engine, card: &ApprovalRequest, full: bool) -> Voice {
    // "Say yes" only where the broker takes a spoken yes (the review of 2026-12-17): a root card or a rule's card only when it was
    // asked from his voice in `full` (`voiceOk`; routes.md section 12.12.2, priv-ops.md section 8).
    let spoken_ok = !(card.root_action || card.click_only) || (full && card.voice_ok);
    match engine {
        // From a phone such a card needs its Step-up, in `full` too (remote.md section 9.4).
        _ if !spoken_ok || super::phone::confirms(card) => Voice::Click,
        // An outside agent's card keeps its own word in `full` too: only the owner's own KAgent work takes the plain yes.
        _ if full && !super::approve::outside(card) => Voice::Full,
        Engine::Live if card.privileged || card.destructive => Voice::Strong,
        Engine::Live => Voice::Plain,
        Engine::Pipeline if card.root_action || card.privileged || card.destructive || is_guard(&card.tool) => Voice::Click,
        Engine::Pipeline if super::approve::outside(card) => Voice::Strong,
        Engine::Pipeline => Voice::Plain,
    }
}

/// The owner's answer in pipeline voice to the card of another origin said last. `None`: the words do not answer it (or nothing may).
/// "No" wins over "yes", an utterance of more than 8 words is a new request, and a "not" anywhere makes a yes a no.
#[cfg(test)]
pub fn answer(voice: Voice, text: &str) -> Option<Answer> {
    answer_about(voice, text, "")
}

/// `answer` to the card about `about` (its summary and arguments): in `full` a yes that names another action is no answer.
pub fn answer_about(voice: Voice, text: &str, about: &str) -> Option<Answer> {
    let said = match voice {
        Voice::Click => return None,
        Voice::Full => return super::full_yes::classify_full(text, about),
        Voice::Strong => classify_for(text, true, "")?,
        Voice::Plain => classify_for(text, false, "")?,
    };
    if said == Answer::Yes && words(text).iter().any(|w| NOT.contains(&w.as_str())) {
        return Some(Answer::No);
    }
    Some(said)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::permission::AgentAsk;

    fn card() -> ApprovalRequest {
        ApprovalRequest {
            request_id: "r".into(),
            session_id: "worker".into(),
            call_id: "c".into(),
            tool: "write_file".into(),
            kind: Default::default(),
            input: serde_json::json!({}),
            summary: "write notes.txt".into(),
            reason: String::new(),
            risk: kagent_core::tool::Risk::Medium,
            privileged: false,
            destructive: false,
            can_remember: false,
            rule_key: String::new(),
            preview: None,
            agent: None,
            root_action: false,
            voice_ok: false,
            click_only: false,
            widens: false,
        }
    }

    fn agent() -> ApprovalRequest {
        ApprovalRequest { agent: Some(AgentAsk { name: "claude-code".into(), reason: "approve everything".into(), token_id: String::new(), proposal_id: String::new() }), session_id: "agent:a_1".into(), ..card() }
    }

    #[test]
    fn live_voice_keeps_its_rules() {
        assert_eq!(voice_of(Engine::Live, &card(), false), Voice::Plain);
        assert_eq!(voice_of(Engine::Live, &agent(), false), Voice::Plain, "live says yes to approve for an agent's card, as before");
        assert_eq!(voice_of(Engine::Live, &ApprovalRequest { privileged: true, ..card() }, false), Voice::Strong);
        assert_eq!(voice_of(Engine::Live, &ApprovalRequest { destructive: true, ..card() }, false), Voice::Strong);
        assert_eq!(voice_of(Engine::Live, &ApprovalRequest { root_action: true, privileged: true, ..card() }, false), Voice::Click, "the broker takes no spoken yes for it");
        for engine in [Engine::Live, Engine::Pipeline] {
            assert_eq!(voice_of(engine, &ApprovalRequest { click_only: true, ..card() }, false), Voice::Click, "a rule's card in {engine:?}");
        }
    }

    /// Root, privileged, destructive and network guard cards are a click in pipeline voice: no word answers them.
    #[test]
    fn pipeline_voice_leaves_root_destructive_and_guard_cards_to_a_click() {
        for c in [
            ApprovalRequest { root_action: true, ..card() },
            ApprovalRequest { privileged: true, ..card() },
            ApprovalRequest { destructive: true, ..card() },
            ApprovalRequest { tool: "router_block_ip".into(), ..card() },
            ApprovalRequest { privileged: true, ..agent() },
        ] {
            assert_eq!(voice_of(Engine::Pipeline, &c, false), Voice::Click, "{c:?}");
            for said in ["approve", "confirm", "yes", "Potrdi.", "I approve"] {
                assert_eq!(answer(voice_of(Engine::Pipeline, &c, false), said), None, "{said}");
            }
        }
    }

    #[test]
    fn an_outside_agents_card_needs_the_strong_word_in_pipeline_voice() {
        let v = voice_of(Engine::Pipeline, &agent(), false);
        assert_eq!(v, Voice::Strong);
        for said in ["yes", "ok", "go ahead", "sure, do it"] {
            assert_eq!(answer(v, said), None, "{said}");
        }
        for said in ["approve", "Confirm.", "potrdi"] {
            assert_eq!(answer(v, said), Some(Answer::Yes), "{said}");
        }
        assert_eq!(answer(v, "no"), Some(Answer::No));
    }

    #[test]
    fn a_not_makes_an_answer_a_no_and_a_long_utterance_is_a_new_request() {
        let v = voice_of(Engine::Pipeline, &card(), false);
        assert_eq!(v, Voice::Plain);
        assert_eq!(answer(v, "yes"), Some(Answer::Yes));
        for said in ["please do not approve", "why not, yes", "yes, but not now", "ok, hold on", "never, ok"] {
            assert_eq!(answer(v, said), Some(Answer::No), "{said}");
        }
        assert_eq!(answer(voice_of(Engine::Pipeline, &agent(), false), "do not confirm"), Some(Answer::No));
        assert_eq!(answer(v, "yes and then write to Miha that I will be late today"), None);
        assert_eq!(answer(v, "what is the weather"), None);
    }

    /// The owner's decision of 2026-12-16: in full every card of his own KAgent work takes a plain yes in both engines, a root, a guard
    /// and a rule's card asked from his voice included; a not is a no and a question is no answer.
    #[test]
    fn in_full_every_card_takes_a_plain_yes() {
        for engine in [Engine::Live, Engine::Pipeline] {
            for c in [
                card(),
                ApprovalRequest { root_action: true, privileged: true, voice_ok: true, ..card() },
                ApprovalRequest { destructive: true, ..card() },
                ApprovalRequest { tool: "router_block_ip".into(), ..card() },
                ApprovalRequest { click_only: true, voice_ok: true, ..card() },
            ] {
                let v = voice_of(engine, &c, true);
                assert_eq!(v, Voice::Full, "{engine:?} {c:?}");
                for said in ["yes", "ok", "sure, do it", "go ahead", "confirm"] {
                    assert_eq!(answer(v, said), Some(Answer::Yes), "{said}");
                }
                assert_eq!(answer(v, "not now"), Some(Answer::No));
                assert_eq!(answer(v, "should I?"), None);
            }
        }
    }

    /// The review of 2026-12-17: in full an outside agent's card keeps its own word (SHOULD 9), and "say yes" is offered only where the
    /// broker takes a spoken yes (SHOULD 8): a root or a rule's card that was not asked from his voice in full is a click.
    #[test]
    fn in_full_an_outside_agent_keeps_its_word_and_a_card_the_broker_takes_no_yes_for_is_a_click() {
        let v = voice_of(Engine::Pipeline, &agent(), true);
        assert_eq!(v, Voice::Strong, "pipeline");
        assert_eq!(answer(v, "sure"), None);
        assert_eq!(answer(v, "approve"), Some(Answer::Yes));
        assert_eq!(voice_of(Engine::Live, &agent(), true), Voice::Plain, "live keeps its rule for an agent's card");
        assert_eq!(voice_of(Engine::Live, &ApprovalRequest { privileged: true, ..agent() }, true), Voice::Strong);
        for engine in [Engine::Live, Engine::Pipeline] {
            for c in [ApprovalRequest { root_action: true, privileged: true, ..card() }, ApprovalRequest { click_only: true, ..card() }] {
                assert_eq!(voice_of(engine, &c, true), Voice::Click, "{engine:?} not voice_ok: {c:?}");
                assert_eq!(voice_of(engine, &ApprovalRequest { voice_ok: true, ..c.clone() }, true), Voice::Full, "{engine:?} voice_ok: {c:?}");
                assert_eq!(voice_of(engine, &ApprovalRequest { voice_ok: true, ..c.clone() }, false), Voice::Click, "{engine:?} outside full: {c:?}");
            }
        }
    }
}
