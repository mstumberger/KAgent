//! The changes to tickets and what they write into the history (tickets.md sections 2 and 4).

use chrono::Utc;
use serde::Deserialize;

use super::store::{project_id, project_name, ProjectFile};
use super::*;

mod clean;

pub(in crate::tickets) use clean::cap_history;
use clean::{answer_notes, chars, check_blocks, check_parent, clean_assignee, clean_description, clean_done_when, clean_labels, clean_links, clean_title, entry, number_of};

/// What a new ticket is made of; a field left out takes its default.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Create {
    pub project: Option<String>,
    pub title: String,
    pub description: String,
    pub state: Option<State>,
    pub priority: Option<Priority>,
    pub labels: Vec<String>,
    pub parent: Option<String>,
    pub links: Vec<Link>,
    pub assignee: Option<String>,
    pub done_when: Vec<String>,
    /// Absent: a legacy ticket, never refused (factory.md section 3.1).
    pub kind: Option<Kind>,
    /// Set only by the daemon from the conversation (never read from a body: factory.md section 3.5).
    #[serde(skip)]
    pub context: Option<context::Context>,
    /// The owner's own words, already checked against the conversation by the tool; kept as notes `by: owner`.
    #[serde(skip)]
    pub answers: Vec<String>,
    /// Set only by the daemon, for a text it took from outside (a capture): factory.md section 12.3.
    #[serde(skip)]
    pub outside_text: bool,
    /// What a move out of the Inbox takes along (factory.md section 12.11).
    #[serde(skip)]
    pub carried: super::out_of_inbox::Carried,
}

/// What a change may touch; a field left out is kept. `parent` and `assignee` take `null` to clear.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Update {
    /// Not changeable: a value here is refused with a clear message.
    pub project: Option<serde_json::Value>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub state: Option<State>,
    pub priority: Option<Priority>,
    pub labels: Option<Vec<String>>,
    #[serde(deserialize_with = "nullable")]
    pub parent: Option<Option<String>>,
    pub links: Option<Vec<Link>>,
    #[serde(deserialize_with = "nullable")]
    pub assignee: Option<Option<String>>,
    pub done_when: Option<Vec<String>>,
    /// The owner's: the tool never sets it (refused for `By::Agent`).
    pub kind: Option<Kind>,
    /// The owner says, in the window, that the text is his own: the only thing that takes `outsideText` off (factory.md section 12.3).
    pub text_is_mine: Option<bool>,
    /// The owner's own words, checked by the tool; appended as notes `by: owner`.
    #[serde(skip)]
    pub answers: Vec<String>,
    /// Appended as a note.
    pub note: Option<String>,
}

/// A selection for `GET /api/tickets`; every part is optional.
#[derive(Debug, Default, Clone)]
pub struct Filter {
    /// A folder path, or `inbox`.
    pub project: Option<String>,
    pub state: Option<State>,
    pub label: Option<String>,
    pub text: Option<String>,
}

pub struct Listing {
    pub projects: Vec<ProjectInfo>,
    pub tickets: Vec<Ticket>,
}


impl Tickets {
    /// A new ticket. `project` is the folder, `None` for the Inbox. Made by `Mover::Other`: nothing starts by it but what section 5.1 starts.
    pub fn create(&self, input: Create, by: By) -> Result<Ticket, TicketError> {
        self.create_as(input, by, Mover::Other)
    }

    /// As `create`, by a caller that knows who asked (factory.md section 12.1).
    pub fn create_as(&self, input: Create, by: By, mover: Mover) -> Result<Ticket, TicketError> {
        let ticket = self.create_saved(input, by)?;
        // The owner's own ticket in a project where a move starts the plan goes through the queue (factory.md section 12.1), never both ways.
        if !desk::pump::changed(self, mover, None, &ticket) {
            // A ready ticket of a work kind goes to the desk (factory.md section 5.1), whoever made it.
            desk::ticket_ready(self, &ticket);
        }
        Ok(ticket)
    }

    pub(super) fn create_saved(&self, input: Create, by: By) -> Result<Ticket, TicketError> {
        let _guard = self.lock.lock().unwrap();
        let project = input.project.clone();
        let title = clean_title(&input.title)?;
        let description = clean_description(&input.description)?;
        let labels = clean_labels(&input.labels)?;
        let done_when = clean_done_when(&input.done_when)?;
        let links = clean_links(&input.links)?;
        let assignee = clean_assignee(input.assignee.as_deref())?;
        let mut labels = labels;
        if input.kind == Some(Kind::SelfWork) && !labels.iter().any(|l| l == kind::SELF_LABEL) {
            labels.push(kind::SELF_LABEL.into());
        }
        let mut notes = answer_notes(&input.answers, 0)?;
        let mut history = vec![entry(by, "created")];
        if !notes.is_empty() {
            history.push(entry(by, "the owner's answers noted"));
        }
        if let Some(text) = input.carried.note {
            notes.push(Note { at: Utc::now(), by: By::Agent, text });
        }
        if input.carried.done_when_by_agent {
            history.push(entry(By::Agent, "doneWhen"));
        }
        let missing = kind::missing(input.kind, project.is_some(), &done_when);
        if !missing.is_empty() {
            return Err(kind::not_ready(&missing));
        }
        let mut file = match self.load(project.as_deref())? {
            Some(f) => f,
            None => self.fresh(project.as_deref()),
        };
        if file.tickets.len() >= MAX_TICKETS {
            return Err(TicketError::Limit(format!(
                "{} already has {MAX_TICKETS} tickets, the most a project holds: delete done or dropped ones, or use another project",
                project_name(project.as_deref())
            )));
        }
        if let Some(parent) = input.parent.as_deref().filter(|p| !p.is_empty()) {
            check_parent(&file, None, parent)?;
        }
        check_blocks(&file, None, &links)?;
        let key = format!("{}-{}", file.prefix, file.next);
        file.next += 1;
        let now = Utc::now();
        let mut ticket = Ticket {
            key: key.clone(),
            project: project.clone(),
            title,
            description,
            state: input.state.unwrap_or(State::Todo),
            priority: input.priority.unwrap_or_default(),
            labels,
            parent: input.parent.filter(|p| !p.is_empty()),
            links,
            assignee,
            done_when,
            kind: input.kind,
            ready: false,
            context: input.context,
            outside_text: input.outside_text,
            from_phone: input.carried.from_phone || kagent_core::audit::remote::current().is_some(),
            notes,
            history,
            out_of_line: Vec::new(),
            jira: None,
            created_at: now,
            updated_at: now,
        };
        ticket.refresh_ready();
        file.tickets.push(ticket.clone());
        self.save(&file)?;
        self.announce(&key, project.as_deref(), false);
        Ok(ticket)
    }

    /// Find the file that holds `key`.
    pub(super) fn locate(&self, key: &str) -> Result<ProjectFile, TicketError> {
        let not_found = || TicketError::NotFound(format!("no ticket {key}"));
        let (prefix, _) = number_of(key).ok_or_else(not_found)?;
        let (files, _) = self.load_all();
        let file = files.into_iter().find(|f| f.prefix == prefix && f.tickets.iter().any(|t| t.key == key)).ok_or_else(not_found)?;
        Ok(file)
    }

    pub fn get(&self, key: &str) -> Result<Ticket, TicketError> {
        let file = self.locate(key)?;
        Ok(file.tickets.into_iter().find(|t| t.key == key).expect("located"))
    }

    /// Change a ticket. The answer is the ticket and the history lines this change added. Made by `Mover::Other`: a move by it starts nothing.
    pub fn update(&self, key: &str, input: Update, by: By) -> Result<(Ticket, Vec<String>), TicketError> {
        self.update_as(key, input, by, Mover::Other)
    }

    /// As `update`, by a caller that knows who asked (factory.md section 12.1). What a change starts comes after the save, outside the lock.
    pub fn update_as(&self, key: &str, input: Update, by: By, mover: Mover) -> Result<(Ticket, Vec<String>), TicketError> {
        let (old, new, said) = self.update_saved(key, input, by, mover)?;
        if !said.is_empty() {
            super::signals::change::changed(self, &old, &new, by);
            desk::pump::changed(self, mover, Some(old.state), &new);
        }
        Ok((new, said))
    }

    fn update_saved(&self, key: &str, input: Update, by: By, mover: Mover) -> Result<(Ticket, Ticket, Vec<String>), TicketError> {
        let _guard = self.lock.lock().unwrap();
        if input.project.is_some() {
            return Err(invalid("project cannot be changed: make a new ticket in the other project"));
        }
        let mut file = self.locate(key)?;
        let idx = file.tickets.iter().position(|t| t.key == key).expect("located");
        let old = file.tickets[idx].clone();
        let mut t = old.clone();
        let mut said: Vec<String> = Vec::new();
        if let Some(title) = &input.title {
            let title = clean_title(title)?;
            if title != t.title {
                said.push("title".into());
                t.title = title;
            }
        }
        if let Some(d) = &input.description {
            let d = clean_description(d)?;
            if d != t.description {
                said.push("description".into());
                t.description = d;
            }
        }
        match input.text_is_mine {
            None => {}
            Some(true) if mover == Mover::OwnerWindow => {
                if t.outside_text {
                    said.push("text: taken as the owner's own".into());
                    t.outside_text = false;
                }
            }
            Some(_) => return Err(invalid("textIsMine: only true, and only from the owner's window")),
        }
        if let Some(s) = input.state {
            if s != t.state {
                said.push(format!("state: {} -> {}", t.state.word(), s.word()));
                t.state = s;
            }
        }
        if let Some(p) = input.priority {
            if p != t.priority {
                said.push(format!("priority: {} -> {}", t.priority.word(), p.word()));
                t.priority = p;
            }
        }
        if let Some(l) = &input.labels {
            let l = clean_labels(l)?;
            if l != t.labels {
                said.push(format!("labels: {}", if l.is_empty() { "none".into() } else { l.join(", ") }));
                t.labels = l;
            }
        }
        if let Some(d) = &input.done_when {
            let d = clean_done_when(d)?;
            if d != t.done_when {
                said.push("doneWhen".into());
                t.done_when = d;
            }
        }
        // A Paired device rewrote the text or the done-when lines: kept on the ticket (factory.md section 12.11).
        if said.iter().any(|w| w == "title" || w == "description" || w == "doneWhen") && kagent_core::audit::remote::current().is_some() {
            t.from_phone = true;
        }
        if let Some(l) = &input.links {
            let l = clean_links(l)?;
            check_blocks(&file, Some(key), &l)?;
            if l != t.links {
                said.push("links".into());
                t.links = l;
            }
        }
        if let Some(p) = &input.parent {
            let p = p.clone().filter(|p| !p.is_empty());
            if let Some(parent) = &p {
                check_parent(&file, Some(key), parent)?;
            }
            if p != t.parent {
                said.push(format!("parent: {} -> {}", t.parent.as_deref().unwrap_or("none"), p.as_deref().unwrap_or("none")));
                t.parent = p;
            }
        }
        if let Some(a) = &input.assignee {
            let a = clean_assignee(a.as_deref())?;
            if a != t.assignee {
                said.push(format!("assignee: {} -> {}", t.assignee.as_deref().unwrap_or("nobody"), a.as_deref().unwrap_or("nobody")));
                t.assignee = a;
            }
        }
        if let Some(k) = input.kind {
            if by == By::Agent {
                return Err(invalid("kind: only the owner changes the kind of a ticket"));
            }
            if t.kind != Some(k) {
                said.push(format!("kind: {} -> {}", t.kind.map_or("none", Kind::word), k.word()));
                t.kind = Some(k);
            }
        }
        if !input.answers.is_empty() {
            let notes = answer_notes(&input.answers, t.notes.len())?;
            t.notes.extend(notes);
            said.push("the owner's answers noted".into());
        }
        if let Some(n) = input.note.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            if chars(n) > MAX_NOTE {
                return Err(invalid(format!("note: at most {MAX_NOTE} characters (it has {})", chars(n))));
            }
            if t.notes.len() >= MAX_NOTES {
                return Err(TicketError::Limit(format!("{key} has {MAX_NOTES} notes, the most one ticket holds")));
            }
            t.notes.push(Note { at: Utc::now(), by, text: n.to_string() });
            said.push("note added".into());
        }
        if said.is_empty() {
            return Ok((old, t, said));
        }
        // A ticket of a kind that is not ready may rest; it may not be put to work (factory.md section 3.3).
        let missing = t.missing();
        if !missing.is_empty() && kind::is_active(t.state) && (t.state != old.state || t.kind != old.kind || old.missing().is_empty()) {
            return Err(kind::not_ready(&missing));
        }
        t.refresh_ready();
        t.updated_at = Utc::now();
        t.history.extend(said.iter().map(|w| entry(by, w.clone())));
        cap_history(&mut t);
        file.tickets[idx] = t.clone();
        let marked = align::mark_changes(&mut file, &old, &t);
        self.save(&file)?;
        self.announce(key, t.project.as_deref(), false);
        for m in marked {
            self.announce(&m, t.project.as_deref(), false);
        }
        Ok((old, t, said))
    }

    /// Delete a ticket; its children lose their parent. The key is not reused (the counter only grows).
    pub fn delete(&self, key: &str) -> Result<(), TicketError> {
        let _guard = self.lock.lock().unwrap();
        let mut file = self.locate(key)?;
        file.tickets.retain(|t| t.key != key);
        for t in file.tickets.iter_mut().filter(|t| t.parent.as_deref() == Some(key)) {
            t.parent = None;
            t.updated_at = Utc::now();
            t.history.push(entry(By::Owner, format!("parent: {key} -> none ({key} was deleted)")));
            cap_history(t);
        }
        self.save(&file)?;
        self.announce(key, file.project.as_deref(), true);
        Ok(())
    }

    /// The tickets that match `filter`, and every project (the Inbox always).
    pub fn list(&self, filter: &Filter) -> Listing {
        let (files, _) = self.load_all();
        let mut projects: Vec<ProjectInfo> = files
            .iter()
            .map(|f| ProjectInfo { id: project_id(f.project.as_deref()), path: f.project.clone(), name: project_name(f.project.as_deref()), prefix: f.prefix.clone(), count: f.tickets.len(), auto_start: None })
            .collect();
        if !projects.iter().any(|p| p.path.is_none()) {
            projects.insert(0, ProjectInfo { id: "inbox".into(), path: None, name: "Inbox".into(), prefix: store::INBOX_PREFIX.into(), count: 0, auto_start: None });
        }
        projects.sort_by_key(|a| (a.path.is_some(), a.name.to_lowercase()));
        let text = filter.text.as_deref().map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
        let mut tickets = Vec::new();
        for f in files {
            let wanted = match filter.project.as_deref() {
                None => true,
                Some("inbox") => f.project.is_none(),
                Some(p) => f.project.as_deref() == Some(p),
            };
            if !wanted {
                continue;
            }
            for t in f.tickets {
                if filter.state.is_some_and(|s| s != t.state) {
                    continue;
                }
                if filter.label.as_deref().is_some_and(|l| !t.labels.iter().any(|x| x.eq_ignore_ascii_case(l))) {
                    continue;
                }
                if let Some(q) = &text {
                    if !(t.key.to_lowercase().contains(q) || t.title.to_lowercase().contains(q) || t.description.to_lowercase().contains(q)) {
                        continue;
                    }
                }
                tickets.push(t);
            }
        }
        Listing { projects, tickets }
    }
}
