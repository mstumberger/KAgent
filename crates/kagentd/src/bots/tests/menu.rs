//! The command menu (bots.md section 11, T1), through the polling task with the fake Telegram.

use super::*;
use crate::bots::desk::{AlertRow, DoctorLine, ModelRow, SessionRow, TicketRow};
use crate::bots::fakes::{data, last_data};
use crate::bots::telegram::COMMANDS;
use crate::bots::Status;

fn session(n: usize) -> SessionRow {
    SessionRow { id: format!("c{n}"), title: format!("Conversation {n}") }
}

#[tokio::test]
async fn the_menu_of_commands_is_set_for_the_owners_chat_only_and_once() {
    let r = rig().await.paired(json!({})).await;
    assert!(eventually(|| !r.api.commands.lock().unwrap().is_empty()).await);
    r.api.update(text(2, 42, "/help"));
    assert!(r.api.until(|s| s.text.starts_with("Commands:")).await);
    let set = r.api.commands.lock().unwrap().clone();
    assert_eq!(set.len(), 1, "once for a pairing, not at every poll");
    assert_eq!(set[0].0, 42, "for the owner's chat");
    assert_eq!(set[0].1, COMMANDS.iter().map(|(n, _)| n.to_string()).collect::<Vec<_>>());
    for needed in ["menu", "sessions", "new", "model", "alerts", "doctor", "tickets", "stop", "help"] {
        assert!(set[0].1.contains(&needed.to_string()), "{needed}");
    }
}

#[tokio::test]
async fn the_menu_and_an_unknown_command_show_buttons_and_start_no_turn() {
    let r = rig().await.paired(json!({})).await;
    r.api.update(text(2, 42, "/menu"));
    assert!(r.api.until(|s| s.text == "KAgent menu" && s.keyboard.is_some()).await);
    for label in ["Status", "Conversations", "Model", "Alerts", "Doctor", "Tickets", "New conversation", "Help"] {
        assert!(last_data(&r.api, label).is_some(), "{label}");
    }
    *r.agent.status.lock().unwrap() = Status { doctor: Some(90), open_alerts: 1, running: 0, runs: 0 };
    let id = r.api.last_id();
    r.api.update(press(3, 42, id, &last_data(&r.api, "Status").unwrap()));
    assert!(r.api.until(|s| s.text == "Health: 90/100\nOpen alerts: 1\nRunning turns: 0").await);
    // The same menu button twice: used up.
    r.api.update(press(4, 42, id, &last_data(&r.api, "Help").unwrap()));
    assert!(eventually(|| r.api.answered.lock().unwrap().len() >= 2).await);
    assert_eq!(r.api.answered.lock().unwrap()[1].1.as_deref(), Some("This button has expired."));

    r.api.update(text(5, 42, "/frobnicate now"));
    assert!(r.api.until(|s| s.text == "I do not know /frobnicate.").await);
    assert!(eventually(|| r.cards() == 2).await, "the menu follows: {:?}", r.api.sent());
    assert!(r.agent.sends().is_empty(), "an unknown command is not a message for the agent");
    // A path is text.
    r.agent.ends_with(TurnStatus::Completed, "it is a file");
    r.api.update(text(6, 42, "/etc/hosts what is this?"));
    assert!(r.api.until(|s| s.text == "it is a file").await);
    assert_eq!(r.agent.sends(), [("s1".to_string(), "/etc/hosts what is this?".to_string())]);
}

#[tokio::test]
async fn sessions_are_a_paged_list_and_a_press_makes_one_the_conversation() {
    let r = rig().await.paired(json!({})).await;
    *r.agent.desk.sessions.lock().unwrap() = (1..=8).map(session).collect();
    r.agent.sessions.lock().unwrap().extend((1..=8).map(|n| (format!("c{n}"), format!("Conversation {n}"))));
    r.api.update(text(2, 42, "/sessions"));
    assert!(r.api.until(|s| s.text.starts_with("Conversations (1/2)")).await, "{:?}", r.api.sent());
    let first = r.api.sent().last().cloned().unwrap();
    let labels: Vec<&str> = first.keyboard.as_ref().unwrap().0.iter().flatten().map(|b| b.text.as_str()).collect();
    assert_eq!(labels, ["Conversation 1", "Conversation 2", "Conversation 3", "Conversation 4", "Conversation 5", "Conversation 6", "Next"]);
    // The next page replaces the message in place, with Previous.
    r.api.update(press(3, 42, r.api.last_id(), &data(first.keyboard.as_ref().unwrap(), "Next").unwrap()));
    assert!(r.api.until(|s| s.edit.is_some() && s.text.starts_with("Conversations (2/2)")).await);
    let page2 = r.api.sent().last().cloned().unwrap();
    assert_eq!(page2.keyboard.as_ref().unwrap().0.iter().flatten().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["Conversation 7", "Conversation 8", "Previous"]);
    // Pick one: the next message goes there.
    r.api.update(press(4, 42, page2.edit.unwrap(), &data(page2.keyboard.as_ref().unwrap(), "Conversation 7").unwrap()));
    assert!(r.api.until(|s| s.text == "Messages now go to: Conversation 7" && s.keyboard.is_none()).await, "{:?}", r.api.sent());
    r.agent.ends_with(TurnStatus::Completed, "ok");
    r.api.update(text(5, 42, "hello there"));
    assert!(r.api.until(|s| s.text == "ok").await);
    assert_eq!(r.agent.sends(), [("c7".to_string(), "hello there".to_string())]);
    // /new leaves it.
    r.api.update(text(6, 42, "/new"));
    assert!(r.api.until(|s| s.text.starts_with("New session.")).await);
    // A conversation that is gone is told so.
    r.agent.sessions.lock().unwrap().retain(|(id, _)| id != "c3");
    r.api.update(text(7, 42, "/sessions"));
    assert!(eventually(|| r.api.sent().iter().filter(|s| s.text.starts_with("Conversations (1/2)")).count() == 2).await);
    r.api.update(press(8, 42, r.api.last_id(), &last_data(&r.api, "Conversation 3").unwrap()));
    assert!(eventually(|| r.api.answered.lock().unwrap().iter().any(|(_, t)| t.as_deref() == Some("That conversation is gone."))).await);
}

#[tokio::test]
async fn the_model_is_picked_provider_first_and_the_checks_of_the_page_apply() {
    let r = rig().await.paired(json!({})).await;
    let model = |p: &str, name: &str| ModelRow { provider_id: p.into(), provider: format!("Provider {p}"), model_ref: format!("{p}::{name}"), name: name.into() };
    *r.agent.desk.models.lock().unwrap() = vec![model("a", "small"), model("a", "big"), model("b", "tiny")];
    *r.agent.desk.model.lock().unwrap() = "a::small".into();
    r.api.update(text(2, 42, "/model"));
    assert!(r.api.until(|s| s.text == "Model now: a::small\nPick a provider:").await, "{:?}", r.api.sent());
    assert!(last_data(&r.api, "Provider a").is_some() && last_data(&r.api, "Provider b").is_some());
    r.api.update(press(3, 42, r.api.last_id(), &last_data(&r.api, "Provider a").unwrap()));
    assert!(r.api.until(|s| s.text.starts_with("Provider a: pick a model")).await);
    let page = r.api.sent().last().cloned().unwrap();
    let labels: Vec<&str> = page.keyboard.as_ref().unwrap().0.iter().flatten().map(|b| b.text.as_str()).collect();
    assert_eq!(labels, ["* small", "big", "Back"], "the one in use is marked");
    // A model the page would refuse is refused: the reason comes back, nothing is set.
    *r.agent.desk.model_refusal.lock().unwrap() = Some("model 'a::big' cannot be used: no key".into());
    r.api.update(press(4, 42, page.edit.unwrap(), &data(page.keyboard.as_ref().unwrap(), "big").unwrap()));
    assert!(eventually(|| r.api.answered.lock().unwrap().iter().any(|(_, t)| t.as_deref().is_some_and(|t| t.starts_with("Not set: model 'a::big' cannot be used")))).await);
    assert!(r.agent.desk.models_set.lock().unwrap().is_empty());
    // The refusal used the buttons up: ask again, and set it.
    *r.agent.desk.model_refusal.lock().unwrap() = None;
    r.api.update(text(5, 42, "/model"));
    assert!(eventually(|| r.api.sent().iter().filter(|s| s.text.starts_with("Model now:")).count() == 2).await);
    r.api.update(press(6, 42, r.api.last_id(), &last_data(&r.api, "Provider a").unwrap()));
    assert!(eventually(|| r.api.sent().iter().filter(|s| s.text.starts_with("Provider a: pick")).count() == 2).await);
    let page = r.api.sent().last().cloned().unwrap();
    r.api.update(press(7, 42, page.edit.unwrap(), &data(page.keyboard.as_ref().unwrap(), "big").unwrap()));
    assert!(r.api.until(|s| s.text == "Model of this conversation: a::big").await, "{:?}", r.api.sent());
    assert_eq!(*r.agent.desk.models_set.lock().unwrap(), [("s1".to_string(), "a::big".to_string())]);
}

#[tokio::test]
async fn alerts_doctor_and_tickets() {
    let r = rig().await.paired(json!({})).await;
    *r.agent.desk.alerts.lock().unwrap() = vec![AlertRow { id: "al1".into(), severity: "high".into(), title: "Disk is full".into() }, AlertRow { id: "al2".into(), severity: "review".into(), title: "New cron job".into() }];
    r.api.update(text(2, 42, "/alerts"));
    assert!(r.api.until(|s| s.text.starts_with("Open alerts (1/1):\n1. [high] Disk is full\n2. [review] New cron job")).await, "{:?}", r.api.sent());
    // Investigate opens a new conversation with the starting message, and it becomes the current one.
    r.agent.ends_with(TurnStatus::Completed, "It is the logs.");
    r.api.update(press(3, 42, r.api.last_id(), &last_data(&r.api, "Investigate 1").unwrap()));
    assert!(r.api.until(|s| s.text == "It is the logs.").await, "{:?}", r.api.sent());
    assert_eq!(r.agent.sends(), [("s1".to_string(), "Investigate Disk is full".to_string())]);
    assert_eq!(r.agent.sessions.lock().unwrap()[0].1, "Alert: Disk is full");
    // Ack from the list.
    r.api.update(text(4, 42, "/alerts"));
    assert!(eventually(|| r.api.sent().iter().filter(|s| s.text.starts_with("Open alerts")).count() == 2).await);
    r.api.update(press(5, 42, r.api.last_id(), &last_data(&r.api, "Ack 2").unwrap()));
    assert!(eventually(|| *r.agent.acked.lock().unwrap() == ["al2".to_string()]).await);

    *r.agent.desk.doctor.lock().unwrap() = (Some(81), vec![DoctorLine { status: "warn".into(), name: "disk /".into(), detail: "88% used".into() }, DoctorLine { status: "ok".into(), name: "swap".into(), detail: "0%".into() }]);
    r.api.update(text(6, 42, "/doctor"));
    assert!(r.api.until(|s| s.text == "Health: 81/100\n[warn] disk /: 88% used\n[ok] swap: 0%").await);

    let many: Vec<TicketRow> = (1..=14).map(|n| TicketRow { key: format!("KA-{n}"), state: "todo".into(), title: format!("Ticket {n}") }).collect();
    *r.agent.desk.tickets.lock().unwrap() = many;
    r.api.update(text(7, 42, "/tickets"));
    assert!(r.api.until(|s| s.text.starts_with("Open tickets (1/2):\nKA-1 [todo] Ticket 1") && s.text.ends_with("KA-12 [todo] Ticket 12")).await, "{:?}", r.api.sent());
    r.api.update(press(8, 42, r.api.last_id(), &last_data(&r.api, "Next").unwrap()));
    assert!(r.api.until(|s| s.edit.is_some() && s.text == "Open tickets (2/2):\nKA-13 [todo] Ticket 13\nKA-14 [todo] Ticket 14").await);
    r.api.update(text(9, 42, "/ticket buy a new disk"));
    assert!(r.api.until(|s| s.text == "Added KA-1 to the Inbox: buy a new disk").await);
    assert_eq!(*r.agent.desk.added.lock().unwrap(), ["buy a new disk".to_string()]);
    r.api.update(text(10, 42, "/ticket"));
    assert!(r.api.until(|s| s.text.starts_with("Send /ticket and the title")).await);
    assert_eq!(r.agent.desk.added.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_menu_button_expires_and_is_no_use_to_another_chat() {
    let r = rig().await.paired(json!({})).await;
    r.api.update(text(2, 42, "/menu"));
    assert!(r.api.until(|s| s.text == "KAgent menu").await);
    let (id, status) = (r.api.last_id(), last_data(&r.api, "Status").unwrap());
    // A press from a stranger's chat, with the real token: not even answered.
    let before = r.api.answered.lock().unwrap().len();
    r.api.update(press(3, 77, id, &status));
    assert!(eventually(|| r.bots.bot.strangers().0 == 1).await);
    assert_eq!(r.api.answered.lock().unwrap().len(), before);
    // After its time the owner's own press is told it expired, and does nothing.
    r.clock.advance(crate::bots::buttons::MENU_TTL + Duration::from_secs(1));
    r.api.update(press(4, 42, id, &status));
    assert!(eventually(|| r.api.answered.lock().unwrap().len() == before + 1).await);
    assert_eq!(r.api.answered.lock().unwrap().last().unwrap().1.as_deref(), Some("This button has expired."));
}

fn titled(id: &str, title: &str, state: kagent_core::workflow::RunState) -> crate::bots::runs_api::RunView {
    let mut run = crate::bots::runs_tg::fixtures::run(id, state, Vec::new());
    run.title = title.into();
    run
}

async fn stop_rig(turns: usize, runs: Vec<crate::bots::runs_api::RunView>) -> Rig {
    let r = rig().await.paired(json!({})).await;
    *r.agent.status.lock().unwrap() = Status { doctor: None, open_alerts: 0, running: turns, runs: 0 };
    r.agent.stopped.store(turns, std::sync::atomic::Ordering::SeqCst);
    *r.agent.flows.runs.lock().unwrap() = runs;
    r
}

#[tokio::test]
async fn stop_with_turns_only_asks_and_stops_the_turns() {
    use kagent_core::workflow::RunState::Done;
    let r = stop_rig(2, vec![titled("run_1", "Old job", Done)]).await;
    r.api.update(text(2, 42, "/stop"));
    assert!(r.api.until(|s| s.text == "Stop everything that is running?\nTurns: 2 running.").await, "{:?}", r.api.sent());
    assert!(r.agent.flows.calls().is_empty(), "nothing is stopped before the press");
    let id = r.api.sent().last().unwrap().id;
    r.api.update(press(3, 42, id, &last_data(&r.api, "Stop everything").unwrap()));
    assert!(r.api.until(|s| s.text == "Stopped 2 running turn(s) and 0 run(s).").await, "{:?}", r.api.sent());
    assert!(r.agent.flows.calls().is_empty());
}

#[tokio::test]
async fn stop_with_runs_only_names_them_and_stops_them_through_the_engine() {
    use kagent_core::workflow::RunState::{Done, Paused, Working};
    let r = stop_rig(0, vec![titled("run_1", "Build it", Working), titled("run_2", "Old job", Done), titled("run_3", "Parked", Paused)]).await;
    r.api.update(text(2, 42, "/stop"));
    let ask = "Stop everything that is running?\nRun: Build it\nRun: Parked";
    assert!(r.api.until(|s| s.text == ask).await, "{:?}", r.api.sent());
    let id = r.api.sent().last().unwrap().id;
    r.api.update(press(3, 42, id, &last_data(&r.api, "Stop everything").unwrap()));
    assert!(r.api.until(|s| s.text == "Stopped 0 running turn(s) and 2 run(s).").await, "{:?}", r.api.sent());
    assert_eq!(r.agent.flows.calls(), ["stop run_1", "stop run_3"]);
}

#[tokio::test]
async fn stop_with_turns_and_runs_stops_both() {
    use kagent_core::workflow::RunState::Working;
    let r = stop_rig(1, vec![titled("run_1", "Build it", Working)]).await;
    r.api.update(text(2, 42, "/stop"));
    assert!(r.api.until(|s| s.text == "Stop everything that is running?\nTurns: 1 running.\nRun: Build it").await, "{:?}", r.api.sent());
    let id = r.api.sent().last().unwrap().id;
    r.api.update(press(3, 42, id, &last_data(&r.api, "Stop everything").unwrap()));
    assert!(r.api.until(|s| s.text == "Stopped 1 running turn(s) and 1 run(s).").await, "{:?}", r.api.sent());
    assert_eq!(r.agent.flows.calls(), ["stop run_1"]);
}

#[tokio::test]
async fn stop_with_nothing_running_says_so_and_asks_nothing() {
    let r = stop_rig(0, Vec::new()).await;
    r.api.update(text(2, 42, "/stop"));
    assert!(r.api.until(|s| s.text == "Nothing is running.").await, "{:?}", r.api.sent());
    assert!(last_data(&r.api, "Stop everything").is_none());
}

#[tokio::test]
async fn a_replayed_stop_button_does_nothing() {
    use kagent_core::workflow::RunState::Working;
    let r = stop_rig(0, vec![titled("run_1", "Build it", Working)]).await;
    r.api.update(text(2, 42, "/stop"));
    assert!(r.api.until(|s| s.text.starts_with("Stop everything that is running?")).await);
    let id = r.api.sent().last().unwrap().id;
    let button = last_data(&r.api, "Stop everything").unwrap();
    r.api.update(press(3, 42, id, &button));
    assert!(r.api.until(|s| s.text.starts_with("Stopped 0 running turn(s) and 1")).await);
    r.api.update(press(4, 42, id, &button));
    assert!(eventually(|| r.api.answered.lock().unwrap().iter().any(|a| a.1.as_deref() == Some("This button has expired."))).await, "{:?}", r.api.answered.lock().unwrap());
    assert_eq!(r.agent.flows.calls(), ["stop run_1"], "stopped once");
    // A button that was never minted does nothing either.
    r.api.update(press(5, 42, id, "t:00000000000000000000"));
    r.settle().await;
    assert_eq!(r.agent.flows.calls().len(), 1);
}
