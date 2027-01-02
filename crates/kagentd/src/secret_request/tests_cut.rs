//! A card whose call ends without the owner (secret-request.md section 3): the wait of the card ends the call, not the agent's clock, and a
//! call that is dropped takes its card down with it.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps, TurnOpts};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Role, ToolCall, Via};
use kagent_core::tool::{Tool, ToolRegistry};
use serde_json::json;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::tests::{bench, bench_waiting, card, VALUE};
use super::tool::NOT_GIVEN;
use super::{NO_CARD, WAIT};

/// Asks for the secret as many times as its second field says, then answers in words.
struct AsksOnce(std::sync::atomic::AtomicUsize, usize);

#[async_trait]
impl ModelClient for AsksOnce {
    async fn complete(&self, _r: ModelRequest, _d: mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if n >= self.1 {
            return Ok(ModelResponse { text: "ok".into(), ..Default::default() });
        }
        let call = ToolCall { id: format!("c{n}"), name: "secret_request".into(), input: json!({"name": "shop-api", "reason": "to read the orders"}) };
        Ok(ModelResponse { tool_calls: vec![call], ..Default::default() })
    }
}

/// The states of the cards that were sent, in order.
fn states(events: &mut broadcast::Receiver<AgentEvent>) -> Vec<String> {
    let mut all = Vec::new();
    while let Ok(ev) = events.try_recv() {
        if let AgentEvent::SecretRequest { state, .. } = ev {
            all.push(state);
        }
    }
    all
}

/// An agent whose model asks for the secret, with the daemon's tool.
fn agent_of(b: &super::tests::Bench) -> Arc<Agent> {
    agent_asking(b, 1)
}

fn agent_asking(b: &super::tests::Bench, times: usize) -> Arc<Agent> {
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(super::tool::SecretRequestTool::new(b.requests.clone(), b.sessions.clone())));
    let (events, _) = broadcast::channel(64);
    let cfg = AgentConfig { model_ref: "p::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(AsksOnce(Default::default(), times)),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: b.sessions.clone(),
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    })
}

/// What the tool answered in the conversation.
async fn answered(agent: &Agent, session: &str) -> Vec<String> {
    agent.messages(session).await.unwrap().into_iter().filter(|m| m.role == Role::Tool).map(|m| m.content).collect()
}

fn owners() -> TurnOpts {
    TurnOpts { by_owner: true, ..Default::default() }
}

/// Through the agent, as a model's call goes in a turn the owner typed, with the wait the daemon has: five minutes pass on a clock
/// that does not wait.
#[tokio::test(start_paused = true)]
async fn a_card_nobody_answers_is_ended_by_its_own_wait_and_not_by_the_limit_of_a_call() {
    let mut b = bench_waiting(false, WAIT).await;
    let agent = agent_of(&b);
    let started = tokio::time::Instant::now();
    agent.send_with(&b.chat, "get the key".into(), Via::Text, owners()).await.unwrap();
    agent.wait_idle(&b.chat).await;
    assert_eq!(answered(&agent, &b.chat).await, [NOT_GIVEN]);
    assert!(started.elapsed() >= WAIT, "{:?}", started.elapsed());
    assert_eq!(states(&mut b.events), ["asked", "closed"]);
    assert!(b.requests.pending().is_empty());
}

/// The conversation began as a chat, but the turn is not one the owner typed at the machine: his Telegram message in a chat he
/// picked there, a captured page's text, a search from the desktop, a comment on a diff (all start a turn the owner did not mark
/// as his). No card goes up.
#[tokio::test]
async fn a_turn_from_telegram_or_one_the_owner_did_not_start_gets_no_card_in_a_conversation_that_began_as_a_chat() {
    for (via, opts, what) in [(Via::Telegram, owners(), "Telegram"), (Via::Text, TurnOpts::default(), "a captured page"), (Via::Agent, TurnOpts::default(), "a report")] {
        let mut b = bench_waiting(false, Duration::from_secs(30)).await;
        let agent = agent_of(&b);
        agent.send_with(&b.chat, "get the key".into(), via, opts).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), agent.wait_idle(&b.chat)).await.unwrap_or_else(|_| panic!("{what}: a card waited"));
        assert_eq!(answered(&agent, &b.chat).await, [super::tool::AT_THE_WINDOW], "{what}");
        assert!(states(&mut b.events).is_empty() && b.requests.pending().is_empty(), "{what}");
    }
}

/// A message from Telegram that is queued into a turn the owner typed is read by that turn: from then on the turn gets no card.
#[tokio::test]
async fn a_typed_turn_that_took_in_a_message_from_telegram_gets_no_more_card() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    let agent = agent_asking(&b, 2);
    agent.send_with(&b.chat, "get the key".into(), Via::Text, owners()).await.unwrap();
    let (id, state) = card(&mut b.events).await;
    assert_eq!(state, "asked", "the typed turn gets its card");
    // While the card waits, a message comes from Telegram and is queued into the turn.
    agent.send_with(&b.chat, "ask me for another one".into(), Via::Telegram, owners()).await.unwrap();
    b.requests.dismiss(&id).unwrap();
    tokio::time::timeout(Duration::from_secs(10), agent.wait_idle(&b.chat)).await.expect("no second card waits");
    assert_eq!(answered(&agent, &b.chat).await, [NOT_GIVEN, super::tool::AT_THE_WINDOW]);
    assert_eq!(states(&mut b.events), ["closed"]);
}

/// The side ways into a running turn: the note of a queued message is there before the turn reads its queue, and spoken words
/// are written into the history beside the queue. Both end the typed turn for a secret card at once.
#[tokio::test]
async fn a_message_that_waits_in_the_queue_and_words_written_beside_it_end_the_typed_turn_at_once() {
    use kagent_core::protocol::Message;
    for spoken in [false, true] {
        let mut b = bench_waiting(false, Duration::from_secs(60)).await;
        let agent = agent_asking(&b, 1);
        agent.send_with(&b.chat, "get the key".into(), Via::Text, owners()).await.unwrap();
        let (id, _) = card(&mut b.events).await;
        assert!(agent.not_typed_because(&b.chat).is_none(), "the typed turn is the owner's");
        match spoken {
            true => agent.append_external(&b.chat, vec![Message::user("spoken words".to_string())]).await.unwrap(),
            false => drop(agent.send_with(&b.chat, "from the phone".into(), Via::Telegram, owners()).await.unwrap()),
        }
        // Not yet read by the turn (its card still waits), and already not the owner's typed turn.
        assert!(agent.not_typed_because(&b.chat).is_some(), "spoken: {spoken}");
        b.requests.dismiss(&id).unwrap();
        agent.wait_idle(&b.chat).await;
    }
}

/// The owner's Stop of the turn, through the agent: the card is taken down, and a value typed after it is refused.
#[tokio::test]
async fn the_owners_stop_of_the_turn_takes_the_card_down() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    let agent = agent_of(&b);
    agent.send_with(&b.chat, "get the key".into(), Via::Text, owners()).await.unwrap();
    let (id, state) = card(&mut b.events).await;
    assert_eq!(state, "asked");
    agent.stop_by_owner(&b.chat).await;
    agent.wait_idle(&b.chat).await;
    assert_eq!(states(&mut b.events), ["closed"]);
    assert!(b.requests.pending().is_empty());
    assert_eq!(b.requests.answer(&id, VALUE.as_bytes()), Err(NO_CARD));
    assert!(b.vault.kept.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_call_that_is_dropped_takes_its_card_down_and_a_value_typed_after_that_is_refused() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    let asked = b.tool.call(json!({"name": "shop-api", "reason": "to read the orders"}), b.ctx(&b.chat));
    tokio::pin!(asked);
    // The card is up, and then the call is dropped as the agent drops one at its limit or at a stop.
    let (id, _) = tokio::select! {
        _ = &mut asked => panic!("nobody answered"),
        seen = card(&mut b.events) => seen,
    };
    assert_eq!(b.requests.pending().len(), 1);
    // Dropped in place: the future is replaced by one that holds nothing.
    asked.set(b.tool.call(json!({}), b.ctx(&b.chat)));
    // A window that opens now gets no card, the open one is told to close it, and what the owner types is not taken.
    assert!(b.requests.pending().is_empty());
    assert_eq!(states(&mut b.events), ["closed"]);
    assert_eq!(b.requests.answer(&id, VALUE.as_bytes()), Err(NO_CARD));
    assert_eq!(b.requests.dismiss(&id), Err(NO_CARD));
    assert!(b.vault.kept.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_limit_of_the_call_is_above_the_wait_for_the_owner_whatever_the_model_names() {
    let b = bench(false).await;
    let a = b.tool.assess(&json!({"name": "shop-api", "reason": "r", "timeout_ms": 1}));
    // The bench's wait of 300 ms, the keyring's 120 s to store, and 30 s.
    assert_eq!(a.timeout_ms, Some(150_300));
    assert!(super::tool::limit_ms(WAIT) > u64::try_from(WAIT.as_millis()).unwrap());
}

#[test]
fn a_cut_inside_a_character_of_the_value_still_masks_the_piece() {
    use super::run::masked;
    let (value, mark) = ("geheim-\u{17e}-made-up-\u{f6}-4471", "[secret:shop-api]");
    // The output was kept from its end and the cut went through the two bytes of a letter: what is left of it reads as a broken one.
    let bytes = value.as_bytes();
    let from = value.find('\u{17e}').unwrap() + 1;
    let tail = String::from_utf8_lossy(&bytes[from..]).into_owned();
    assert!(tail.starts_with('\u{FFFD}'));
    assert_eq!(masked(&format!("{tail} and more"), "shop-api", value), format!("{mark} and more"));
    // Or it was kept from its start and ends inside a letter.
    let to = value.find('\u{f6}').unwrap() + 1;
    let head = String::from_utf8_lossy(&bytes[..to]).into_owned();
    assert!(head.ends_with('\u{FFFD}'));
    assert_eq!(masked(&format!("token={head}"), "shop-api", value), format!("token={mark}"));
    // A broken character with nothing of the value after it is left as it is.
    assert_eq!(masked("\u{FFFD} other text", "shop-api", value), "\u{FFFD} other text");
}

/// The owner typed the value and the page was told it was taken: a call that is dropped while the keyring still stores it (a Stop, the
/// call's limit) does not lose it, and the record is written.
#[tokio::test]
async fn a_value_the_owner_typed_is_stored_although_the_call_is_dropped_meanwhile() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    b.vault.slow_ms.store(300, std::sync::atomic::Ordering::SeqCst);
    let asked = b.tool.call(json!({"name": "shop-api", "reason": "to read the orders"}), b.ctx(&b.chat));
    tokio::pin!(asked);
    let (id, _) = tokio::select! {
        _ = &mut asked => panic!("nobody answered"),
        seen = card(&mut b.events) => seen,
    };
    b.requests.answer(&id, VALUE.as_bytes()).unwrap();
    // The call takes the value and begins to store it; then it is dropped.
    tokio::select! {
        _ = &mut asked => panic!("the keyring is slow"),
        () = tokio::time::sleep(Duration::from_millis(100)) => {}
    }
    asked.set(b.tool.call(json!({}), b.ctx(&b.chat)));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(b.vault.kept.lock().unwrap().get("shop-api").map(String::as_str), Some(VALUE));
    let log = std::fs::read_to_string(b.dir.path().join("audit.jsonl")).unwrap();
    assert!(log.contains("\"agentSecret\":\"stored\"") && !log.contains(VALUE), "{log}");
}

/// The keyring refuses after the page was told "taken": the window is told, by an event without the value.
#[tokio::test]
async fn a_keyring_that_refuses_the_typed_value_is_told_to_the_window() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    b.vault.refuses.store(true, std::sync::atomic::Ordering::SeqCst);
    let asked = b.tool.call(json!({"name": "shop-api", "reason": "to read the orders"}), b.ctx(&b.chat));
    tokio::pin!(asked);
    let (id, _) = tokio::select! {
        _ = &mut asked => panic!("nobody answered"),
        seen = card(&mut b.events) => seen,
    };
    b.requests.answer(&id, VALUE.as_bytes()).unwrap();
    assert_eq!(asked.await.unwrap().content, super::tool::FAILED);
    assert_eq!(states(&mut b.events), ["failed", "closed"]);
}

/// How many processes are in the group `pgid`.
fn in_group(pgid: u32) -> usize {
    let stats = std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| std::fs::read_to_string(e.path().join("stat")).ok());
    stats.filter(|stat| stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(2)).and_then(|g| g.parse::<u32>().ok()) == Some(pgid)).count()
}

/// What the command leaves running (`cmd &`) has the secret in its environment: it does not outlive the call, at the command's end
/// and when the call is dropped.
#[tokio::test]
async fn nothing_the_command_started_outlives_the_call_with_the_secret() {
    let mut b = bench(false).await;
    b.vault.kept.lock().unwrap().insert("k".into(), VALUE.into());
    for dropped in [false, true] {
        let file = b.dir.path().join(format!("pgid-{dropped}"));
        let tail = if dropped { "sleep 60" } else { "true" };
        let input = json!({"command": format!("echo $$ > '{}'; sleep 60 >/dev/null 2>&1 & {tail}", file.display()), "secret_env": {"API_KEY": "secret:k"}});
        let call = b.run.call(input, b.ctx(&b.chat));
        tokio::pin!(call);
        let pgid = || std::fs::read_to_string(&file).ok().and_then(|t| t.trim().parse::<u32>().ok());
        if dropped {
            tokio::select! {
                _ = &mut call => panic!("the command sleeps"),
                () = async {
                    super::tests::click(&mut b.events, &b.broker, true).await;
                    while pgid().is_none_or(|g| in_group(g) < 2) {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                } => {}
            }
            call.set(b.run.call(json!({}), b.ctx(&b.chat)));
        } else {
            let (out, _) = tokio::join!(&mut call, super::tests::click(&mut b.events, &b.broker, true));
            assert!(!out.unwrap().is_error);
        }
        let pgid = pgid().expect("the command ran");
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while in_group(pgid) > 0 && std::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(in_group(pgid), 0, "dropped: {dropped}");
    }
}
