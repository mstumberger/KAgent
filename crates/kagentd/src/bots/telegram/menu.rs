//! The commands of the chat and the lists behind the menu (bots.md section 11). Part of `Bot`.

use std::sync::Arc;
use super::{command, Bot, Command, COMMANDS, HELP};
use crate::bots::buttons::{Action, Menu, MENU_TTL};
use crate::bots::format;
use crate::bots::settings::Pairing;
use crate::bots::telegram_api::Markup;

/// Items on a page of a list.
const PER_PAGE: usize = 6;
/// Tickets are a line each, so a page holds more.
const TICKETS_PER_PAGE: usize = 12;
/// How many conversations the list reads.
const SESSIONS: usize = 40;

type Rows = Vec<Vec<(String, Action)>>;

fn menu(label: &str, m: Menu) -> (String, Action) {
    (label.to_string(), Action::Menu(m))
}

fn cut(text: &str, max: usize) -> String {
    let t: String = text.chars().take(max).collect();
    if t.len() < text.len() { format!("{t}...") } else { t }
}

/// The Previous / Next row of page `page` of `pages`; none when there is a single page.
fn nav(list: &str, page: usize, pages: usize) -> Option<Vec<(String, Action)>> {
    let mut row = Vec::new();
    if page > 0 {
        row.push(menu("Previous", Menu::Page { list: list.into(), page: page - 1 }));
    }
    if page + 1 < pages {
        row.push(menu("Next", Menu::Page { list: list.into(), page: page + 1 }));
    }
    (!row.is_empty()).then_some(row)
}

/// The page of `items` (a label and an action each, one a row) and the Previous / Next row.
fn paged(items: Vec<(String, Action)>, list: &str, page: usize) -> (Rows, usize, usize) {
    let pages = items.len().div_ceil(PER_PAGE).max(1);
    let page = page.min(pages - 1);
    let mut rows: Rows = items.into_iter().skip(page * PER_PAGE).take(PER_PAGE).map(|i| vec![i]).collect();
    rows.extend(nav(list, page, pages));
    (rows, page, pages)
}

impl Bot {
    /// What a message of the owner's chat asks for.
    pub(super) async fn command(self: &Arc<Self>, chat: i64, command: Command, reply_to: Option<i64>) {
        match command {
            Command::Other => tracing::info!(chat, "telegram: a command for another bot is dropped"),
            Command::Start(_) => {
                if let Some(p) = self.paired() {
                    self.status_message(chat, Some(&p)).await;
                }
            }
            Command::Text(text) => {
                if !self.take_waiting(chat, &text, reply_to).await && !self.more_as_file(chat, &text).await {
                    self.turn(chat, &text).await;
                }
            }
            Command::Runs => self.show_runs(chat, 0, None).await,
            Command::Run => self.show_workflows(chat, None).await,
            Command::Cancel => self.cancel_waiting(chat).await,
            Command::New => {
                self.inner.lock().unwrap().session = None;
                self.say(chat, "New session. The next message starts a fresh conversation.").await;
            }
            Command::Status => self.status_message(chat, None).await,
            Command::Stop => self.ask_stop(chat).await,
            Command::Help => self.say(chat, HELP).await,
            Command::Menu => self.show_menu(chat).await,
            Command::Sessions => self.show_list(chat, "sessions", 0, None).await,
            Command::Model => self.show_list(chat, "providers", 0, None).await,
            Command::Alerts => self.show_list(chat, "alerts", 0, None).await,
            Command::Tickets => self.show_list(chat, "tickets", 0, None).await,
            Command::Doctor => self.doctor_message(chat).await,
            Command::Markets => self.market_message(chat, true).await,
            Command::Events => self.market_message(chat, false).await,
            Command::Ticket(text) => self.add_ticket(chat, &text).await,
            Command::Unknown(name) => {
                self.say(chat, &format!("I do not know /{name}.")).await;
                self.show_menu(chat).await;
            }
        }
    }

    /// `/markets` and `/events`: what market watch says, or why it cannot (bots.md section 11).
    async fn market_message(&self, chat: i64, watchlist: bool) {
        let text = match self.markets.get() {
            Some(port) if watchlist => port.watchlist_text(),
            Some(port) => port.events_text(),
            None => "Market watch is not running.".to_string(),
        };
        self.say(chat, &text).await;
    }

    async fn status_message(&self, chat: i64, paired: Option<&Pairing>) {
        let status = self.agent.status().await;
        let text = super::status_text(&status);
        match paired {
            Some(p) => self.say(chat, &format!("Paired with @{} since {}.\n{text}", self.username(), p.paired_at)).await,
            None => self.say(chat, &text).await,
        }
    }

    /// `/menu`: the commands as buttons.
    pub(super) async fn show_menu(&self, chat: i64) {
        let rows: Rows = vec![
            vec![menu("Status", Menu::Command("status")), menu("Conversations", Menu::Command("sessions"))],
            vec![menu("Model", Menu::Command("model")), menu("Alerts", Menu::Command("alerts"))],
            vec![menu("Doctor", Menu::Command("doctor")), menu("Tickets", Menu::Command("tickets"))],
            vec![menu("New conversation", Menu::Command("new")), menu("Help", Menu::Command("help"))],
        ];
        if let Err(e) = self.send_buttons(chat, "KAgent menu", Markup::None, rows, MENU_TTL).await {
            tracing::warn!("telegram: the menu was not sent: {e}");
        }
    }

    /// The conversation messages go to now, if there is one.
    fn session_id(&self) -> Option<String> {
        self.inner.lock().unwrap().session.clone()
    }

    /// Telegram's "/" menu for the owner's chat (bots.md section 11): set once for each pairing and token.
    pub async fn publish_commands(&self) {
        let Some(owner) = self.paired() else { return };
        if self.inner.lock().unwrap().commands_for == Some(owner.chat_id) {
            return;
        }
        match self.api().set_my_commands(owner.chat_id, &COMMANDS).await {
            Ok(_) => self.inner.lock().unwrap().commands_for = Some(owner.chat_id),
            Err(e) => tracing::warn!("telegram: the menu of commands was not set: {e}"),
        }
    }

    /// The runs `/stop` would stop: every run that is not over (planning, waiting, working or paused).
    fn open_runs(&self) -> Vec<(String, String)> {
        self.agent.runs().into_iter().filter(|r| !r.state.is_final()).map(|r| (r.id, r.title)).collect()
    }

    /// `/stop` says what it would stop, by name, and asks first; with nothing running it says so.
    async fn ask_stop(&self, chat: i64) {
        let turns = self.agent.status().await.running;
        let runs = self.open_runs();
        if turns == 0 && runs.is_empty() {
            self.say(chat, "Nothing is running.").await;
            return;
        }
        let mut text = String::from("Stop everything that is running?");
        if turns > 0 {
            text.push_str(&format!("\nTurns: {turns} running."));
        }
        for (_, title) in &runs {
            text.push_str(&format!("\nRun: {}", cut(title, 60)));
        }
        let rows: Rows = vec![vec![menu("Stop everything", Menu::StopAll), menu("Cancel", Menu::Dismiss)]];
        if let Err(e) = self.send_buttons(chat, &text, Markup::None, rows, MENU_TTL).await {
            tracing::warn!("telegram: the question was not sent: {e}");
        }
    }

    async fn doctor_message(&self, chat: i64) {
        let (score, lines) = self.agent.doctor().await;
        let mut text = match score {
            Some(score) => format!("Health: {score}/100"),
            None => "Health: not checked now".to_string(),
        };
        for l in lines {
            text.push_str(&format!("\n[{}] {}: {}", l.status, l.name, l.detail));
        }
        self.say(chat, &text).await;
    }

    async fn add_ticket(&self, chat: i64, text: &str) {
        let title = text.trim();
        if title.is_empty() {
            return self.say(chat, "Send /ticket and the title of the ticket: /ticket fix the backup script").await;
        }
        match self.agent.add_ticket(title) {
            Ok(key) => self.say(chat, &format!("Added {key} to the Inbox: {}", cut(title, 120))).await,
            Err(why) => self.say(chat, &format!("The ticket was not added: {why}")).await,
        }
    }

    /// A list as a new message (`edit` is `None`) or in place of the message that asked for the next page.
    pub(super) async fn show_list(&self, chat: i64, list: &str, page: usize, edit: Option<i64>) {
        let Some((text, rows)) = self.build_list(list, page).await else {
            return self.say(chat, "That list is gone.").await;
        };
        let sent = match edit {
            Some(message) => self.edit_buttons(chat, message, &text, Markup::None, rows, MENU_TTL).await,
            None => self.send_buttons(chat, &text, Markup::None, rows, MENU_TTL).await.map(|_| ()),
        };
        if let Err(e) = sent {
            tracing::warn!("telegram: a list was not shown: {e}");
        }
    }

    /// The text and the buttons of a page of a list.
    async fn build_list(&self, list: &str, page: usize) -> Option<(String, Rows)> {
        match list {
            "sessions" => {
                let current = self.inner.lock().unwrap().session.clone();
                let items: Vec<(String, Action)> = self
                    .agent
                    .sessions(SESSIONS)
                    .await
                    .into_iter()
                    .map(|s| (format!("{}{}", if current.as_deref() == Some(s.id.as_str()) { "* " } else { "" }, cut(&s.title, 40)), Action::Menu(Menu::PickSession(s.id))))
                    .collect();
                if items.is_empty() {
                    return Some(("No conversations yet. Send a message to start one.".into(), Vec::new()));
                }
                let (rows, page, pages) = paged(items, "sessions", page);
                Some((format!("Conversations ({}/{pages}). Messages go to the one marked *, or the one you pick:", page + 1), rows))
            }
            "providers" => {
                let current = self.agent.current_model(self.session_id().as_deref()).await;
                let mut seen: Vec<(String, String)> = Vec::new();
                for m in self.agent.models() {
                    if !seen.iter().any(|(id, _)| *id == m.provider_id) {
                        seen.push((m.provider_id, m.provider));
                    }
                }
                if seen.is_empty() {
                    return Some((format!("No chat model is enabled. Model now: {current}"), Vec::new()));
                }
                let items: Vec<(String, Action)> = seen.into_iter().map(|(id, name)| (cut(&name, 40), Action::Menu(Menu::Page { list: format!("models:{id}"), page: 0 }))).collect();
                let (rows, ..) = paged(items, "providers", page);
                Some((format!("Model now: {current}\nPick a provider:"), rows))
            }
            other => {
                if let Some(provider) = other.strip_prefix("models:") {
                    return self.models_page(provider, page).await;
                }
                match other {
                    "alerts" => self.alerts_page(page),
                    "tickets" => self.tickets_page(page),
                    _ => None,
                }
            }
        }
    }

    async fn models_page(&self, provider: &str, page: usize) -> Option<(String, Rows)> {
        let current = self.agent.current_model(self.session_id().as_deref()).await;
        let models: Vec<_> = self.agent.models().into_iter().filter(|m| m.provider_id == provider).collect();
        let name = models.first()?.provider.clone();
        let items: Vec<(String, Action)> = models.into_iter().map(|m| (format!("{}{}", if m.model_ref == current { "* " } else { "" }, cut(&m.name, 40)), Action::Menu(Menu::SetModel(m.model_ref)))).collect();
        let (mut rows, ..) = paged(items, &format!("models:{provider}"), page);
        rows.push(vec![menu("Back", Menu::Page { list: "providers".into(), page: 0 })]);
        Some((format!("{name}: pick a model for this conversation (now: {current}). Marked * is the one in use."), rows))
    }

    fn alerts_page(&self, page: usize) -> Option<(String, Rows)> {
        let alerts = self.agent.alerts();
        if alerts.is_empty() {
            return Some(("No open alerts.".into(), Vec::new()));
        }
        let pages = alerts.len().div_ceil(PER_PAGE).max(1);
        let page = page.min(pages - 1);
        let mut text = format!("Open alerts ({}/{pages}):", page + 1);
        let mut rows: Rows = Vec::new();
        for (i, a) in alerts.iter().enumerate().skip(page * PER_PAGE).take(PER_PAGE) {
            text.push_str(&format!("\n{}. [{}] {}", i + 1, a.severity, cut(&a.title, 80)));
            rows.push(vec![menu(&format!("Ack {}", i + 1), Menu::AckAlert(a.id.clone())), menu(&format!("Investigate {}", i + 1), Menu::Investigate(a.id.clone()))]);
        }
        rows.extend(nav("alerts", page, pages));
        Some((text, rows))
    }

    fn tickets_page(&self, page: usize) -> Option<(String, Rows)> {
        let tickets = self.agent.tickets();
        if tickets.is_empty() {
            return Some(("No open tickets. /ticket <text> adds one.".into(), Vec::new()));
        }
        let pages = tickets.len().div_ceil(TICKETS_PER_PAGE).max(1);
        let page = page.min(pages - 1);
        let mut text = format!("Open tickets ({}/{pages}):", page + 1);
        for t in tickets.iter().skip(page * TICKETS_PER_PAGE).take(TICKETS_PER_PAGE) {
            text.push_str(&format!("\n{} [{}] {}", t.key, t.state, cut(&t.title, 80)));
        }
        Some((text, nav("tickets", page, pages).into_iter().collect()))
    }

    /// A button of the menu. The answer is what the press is told.
    pub(super) async fn menu_press(self: &Arc<Self>, chat: i64, message: i64, what: Menu) -> String {
        match what {
            Menu::Command(name) => {
                self.command(chat, command(&format!("/{name}"), &self.username()), None).await;
                String::new()
            }
            Menu::Page { list, page } => {
                self.show_list(chat, &list, page, Some(message)).await;
                String::new()
            }
            Menu::PickSession(id) => {
                if !self.agent.session_exists(&id).await {
                    return "That conversation is gone.".into();
                }
                let title = self.agent.sessions(SESSIONS).await.into_iter().find(|s| s.id == id).map(|s| s.title).unwrap_or_default();
                self.inner.lock().unwrap().session = Some(id);
                self.finish(chat, message, &format!("Messages now go to: {}", cut(&title, 80))).await;
                "Picked".into()
            }
            Menu::SetModel(model) => {
                let session = match self.session().await {
                    Ok(session) => session,
                    Err(e) => return format!("No conversation: {e:#}"),
                };
                match self.agent.set_model(&session, &model).await {
                    Ok(()) => {
                        self.finish(chat, message, &format!("Model of this conversation: {model}")).await;
                        "Model set".into()
                    }
                    Err(why) => cut(&format!("Not set: {why}"), 190),
                }
            }
            Menu::Investigate(alert) => {
                let Some((title, prompt)) = self.agent.investigation(&alert) else { return "That alert is gone.".into() };
                match self.agent.new_session(&title).await {
                    Ok(id) => {
                        self.inner.lock().unwrap().session = Some(id);
                        self.finish(chat, message, &format!("Looking into it in a new conversation: {}", cut(&title, 80))).await;
                        self.turn(chat, &prompt).await;
                        String::new()
                    }
                    Err(e) => format!("Could not start: {e:#}"),
                }
            }
            Menu::AckAlert(alert) => {
                let done = self.agent.ack_alert(&alert);
                self.show_list(chat, "alerts", 0, Some(message)).await;
                if done { "Acknowledged".into() } else { "That alert is gone.".into() }
            }
            Menu::StopAll => {
                let stopped = self.agent.stop_all().await;
                // The runs go through the function the board's Stop uses; the list is read again now.
                let (mut runs, mut failed) = (0, Vec::new());
                for (id, title) in self.open_runs() {
                    match self.agent.stop_run(&id).await {
                        Ok(()) => runs += 1,
                        Err(why) => failed.push(format!("{}: {why}", cut(&title, 40))),
                    }
                }
                let mut line = format!("Stopped {stopped} running turn(s) and {runs} run(s).");
                for f in failed {
                    line.push_str(&format!("\nNot stopped: {f}"));
                }
                if let Some(warning) = self.agent.stop_warning() {
                    line.push_str(&format!("\n{warning}"));
                }
                self.finish(chat, message, &line).await;
                "Stopped".into()
            }
            Menu::Dismiss => {
                self.finish(chat, message, "Cancelled.").await;
                String::new()
            }
        }
    }

    /// The message says how it ended, and has no buttons.
    async fn finish(&self, chat: i64, message: i64, text: &str) {
        if let Err(e) = self.edit_buttons(chat, message, format::cut(text, format::MAX_INPUT), Markup::None, Vec::new(), MENU_TTL).await {
            tracing::warn!("telegram: a message could not show how it ended: {e}");
        }
    }
}
