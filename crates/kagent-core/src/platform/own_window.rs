//! KAgent's own window, for the tools that click and type (time-tracker.md section 13.7.1): `input`, `message` and the xdotool way of
//! `terminal` refuse to put a click or a key into it, checked where the input is made. The page of KAgent holds the owner's token, and its
//! Confirm of the day review writes worklogs: a click there is the owner's only.
//!
//! Where an input lands: keys go to the window the call names (found, checked, then activated by its id) or else to the active window; a
//! click goes to the window under the pointer, read after the pointer moved. When that cannot be read (Wayland, a window without class and
//! title), the input is refused while KAgent's window is the active one, and while the page's confirmation of the review is open (the page
//! says so, `set_confirm_open`).

use async_trait::async_trait;

use super::active::{focused_window, parse_xprop_props, Focused};
use crate::tool::ToolContext;
use crate::tools::exec::{exec, ExecResult};

/// The answer when the input would land in KAgent's window.
pub const REFUSED: &str = "not done: KAgent's own window is the owner's, the agent does not click or type into it";
/// The answer when where it lands cannot be read and KAgent's window is active, or its confirmation is open.
pub const REFUSED_UNKNOWN: &str =
    "not done: where this input lands cannot be read here, and KAgent's own window is the active one or its confirmation is open; the agent does not click or type into KAgent's window. To go on, activate the target window first (`windows activate`), then send the input again";

/// Classes of the browsers a page of KAgent may be open in (lower case, a part of the class).
const BROWSERS: [&str; 6] = ["brave", "chrom", "edge", "vivaldi", "opera", "firefox"];

/// A window of KAgent: its class holds `kagent` (the app window, a second daemon's, the Tauri host), or a browser window shows KAgent's
/// page (its title is the page's, `KAgent`, with the browser's name after a dash).
pub fn is_kagent(f: &Focused) -> bool {
    let class = f.class.to_ascii_lowercase();
    if class.contains("kagent") {
        return true;
    }
    let t = f.title.trim();
    BROWSERS.iter().any(|b| class.contains(b)) && (t == "KAgent" || ["KAgent - ", "KAgent \u{2013} ", "KAgent \u{2014} "].iter().any(|p| t.starts_with(p)))
}

/// What is known of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Window(Focused),
    Unknown,
}

impl Target {
    /// A read window; one without class and title (a frame, a window that went) is not known.
    pub fn from(read: Result<Option<Focused>, String>) -> Self {
        match read {
            Ok(Some(f)) if !(f.class.is_empty() && f.title.trim().is_empty()) => Target::Window(f),
            _ => Target::Unknown,
        }
    }
}

/// The refusal of an input that lands in `target`, `active` being the active window (pure).
pub fn refusal(target: &Target, active: &Target, confirm_open: bool) -> Option<&'static str> {
    match target {
        Target::Window(f) => is_kagent(f).then_some(REFUSED),
        Target::Unknown => (matches!(active, Target::Window(f) if is_kagent(f)) || confirm_open).then_some(REFUSED_UNKNOWN),
    }
}

/// How long a page's word holds: it says it again every 60 s while its confirmation is open.
pub const CONFIRM_SECS: i64 = 120;
/// At most this many open confirmations are kept (one per page that has one open; more is a page gone wrong, and the oldest goes).
const MAX_OPENERS: usize = 32;

/// The open confirmations of the review, by the id the page gave each (time-tracker.md section 13.7.1), with the instant each lapses (unix
/// milliseconds). Closing one removes only its own id: another page's open confirmation stays. The flag only ever blocks input.
#[derive(Debug, Default)]
pub struct Openers(std::collections::HashMap<String, i64>);

impl Openers {
    pub fn set(&mut self, id: &str, open: bool, now_ms: i64) {
        self.0.retain(|_, until| *until > now_ms);
        if open {
            if self.0.len() >= MAX_OPENERS && !self.0.contains_key(id) {
                if let Some(oldest) = self.0.iter().min_by_key(|(_, u)| **u).map(|(k, _)| k.clone()) {
                    self.0.remove(&oldest);
                }
            }
            self.0.insert(id.to_string(), now_ms + CONFIRM_SECS * 1000);
        } else {
            self.0.remove(id);
        }
    }

    pub fn open(&self, now_ms: i64) -> bool {
        self.0.values().any(|until| *until > now_ms)
    }
}

static OPENERS: std::sync::LazyLock<std::sync::Mutex<Openers>> = std::sync::LazyLock::new(Default::default);

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The page `id` opened (or closed) its confirmation of the review (`POST /api/time/review/confirm`, the owner's route).
pub fn set_confirm_open(id: &str, open: bool) {
    OPENERS.lock().unwrap_or_else(|e| e.into_inner()).set(id, open, now_ms());
}

/// A source of confirmations that stand as long as a state says so (a run's push card that waits for the owner's click, workflows.md
/// section 30.8): asked at each check, so nothing lapses or needs a timer. Each id is one open card.
pub type Standing = dyn Fn() -> Vec<String> + Send + Sync;

static STANDING: std::sync::LazyLock<std::sync::Mutex<Vec<std::sync::Weak<Standing>>>> = std::sync::LazyLock::new(Default::default);

/// Add a source; it is asked while its owner keeps the `Arc` (an engine), and dropped after.
pub fn add_standing(source: &std::sync::Arc<Standing>) {
    let mut all = STANDING.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|w| w.strong_count() > 0);
    all.push(std::sync::Arc::downgrade(source));
}

/// The ids of every standing confirmation now.
pub fn standing() -> Vec<String> {
    let sources: Vec<_> = STANDING.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(std::sync::Weak::upgrade).collect();
    sources.iter().flat_map(|s| s()).collect()
}

/// A confirmation of the review is open, or a pairing code is on the page (remote.md section 3.3).
pub fn confirm_open() -> bool {
    OPENERS.lock().unwrap_or_else(|e| e.into_inner()).open(now_ms()) || crate::remote::shown::code_on_screen()
}

/// The refusal while a standing card waits (`push:<run>:<task>` or `pull:<run>:<task>`): it names the run and the page, and sends the model
/// nowhere else, since no other window helps until the owner answered it.
pub fn card_refusal(id: &str) -> String {
    let mut parts = id.splitn(3, ':');
    let (kind, run, task) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let what = if kind == "pull" { "pull request" } else { "push" };
    let clean = |s: &str| crate::workflow::worktree::clean_line(s, 40);
    format!(
        "not done: where this input lands cannot be read here, and a {what} card of run {} (task {}) waits for the owner on the run's page in KAgent's window; no click or key is sent until he answered it there",
        clean(run),
        clean(task)
    )
}

/// How this session takes synthetic input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    X11,
    Wayland,
}

/// Where an input lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Landing {
    /// The window with this id (X11).
    Window(String),
    /// The active window.
    Active,
    /// The window under the pointer (X11).
    Pointer,
    /// Nobody can say (Wayland's pointer).
    Unknown,
}

/// The desktop as the input tools use it: what they read and what they run. The real one runs xdotool, xprop and ydotool; tests give a fake.
#[async_trait]
pub trait Desk: Send + Sync {
    fn session(&self) -> Session;
    fn has(&self, program: &str) -> bool;
    fn confirm_open(&self) -> bool;
    /// The standing cards that wait for the owner's click (`standing`).
    fn standing_cards(&self) -> Vec<String>;
    async fn active(&self, ctx: &ToolContext) -> Result<Option<Focused>, String>;
    /// The class, title and process of a window (X11).
    async fn window(&self, ctx: &ToolContext, id: &str) -> Result<Option<Focused>, String>;
    /// An `xdotool search` (`--name <regex>`, `--pid <pid>`): the first window found, or the last.
    async fn search(&self, ctx: &ToolContext, by: &[String], last: bool) -> Result<Option<String>, String>;
    /// The window under the pointer (X11).
    async fn pointer(&self, ctx: &ToolContext) -> Result<Option<String>, String>;
    async fn run(&self, ctx: &ToolContext, argv: &[String]) -> anyhow::Result<ExecResult>;
}

/// `xdotool getmouselocation --shell` prints `X=`, `Y=`, `SCREEN=`, `WINDOW=<decimal id>`.
pub fn parse_pointer_window(out: &str) -> Option<String> {
    out.lines().find_map(|l| l.trim().strip_prefix("WINDOW=")).map(str::trim).filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()) && *w != "0").map(String::from)
}

/// The desktop of this session.
pub struct RealDesk;

#[async_trait]
impl Desk for RealDesk {
    fn session(&self) -> Session {
        if super::wayland() { Session::Wayland } else { Session::X11 }
    }
    fn has(&self, program: &str) -> bool {
        crate::tools::xdg::which(program).is_some()
    }
    fn confirm_open(&self) -> bool {
        confirm_open()
    }
    fn standing_cards(&self) -> Vec<String> {
        standing()
    }
    async fn active(&self, ctx: &ToolContext) -> Result<Option<Focused>, String> {
        focused_window(ctx).await
    }
    async fn window(&self, ctx: &ToolContext, id: &str) -> Result<Option<Focused>, String> {
        let r = exec(ctx, &["xprop", "-id", id, "_NET_WM_NAME", "WM_NAME", "WM_CLASS", "_NET_WM_PID"]).run().await.map_err(|e| e.to_string())?;
        Ok(r.success().then(|| parse_xprop_props(&r.stdout)))
    }
    async fn search(&self, ctx: &ToolContext, by: &[String], last: bool) -> Result<Option<String>, String> {
        let mut argv = vec!["xdotool".to_string(), "search".into()];
        argv.extend(by.iter().cloned());
        let r = exec(ctx, &argv).run().await.map_err(|e| e.to_string())?;
        let mut ids = r.stdout.lines().map(str::trim).filter(|l| !l.is_empty());
        Ok(if last { ids.next_back() } else { ids.next() }.map(String::from))
    }
    async fn pointer(&self, ctx: &ToolContext) -> Result<Option<String>, String> {
        let r = exec(ctx, &["xdotool", "getmouselocation", "--shell"]).run().await.map_err(|e| e.to_string())?;
        Ok(parse_pointer_window(&r.stdout))
    }
    async fn run(&self, ctx: &ToolContext, argv: &[String]) -> anyhow::Result<ExecResult> {
        exec(ctx, argv).run().await
    }
}

/// The refusal of an input that lands at `landing`, or none.
pub async fn check(desk: &dyn Desk, ctx: &ToolContext, landing: Landing) -> Option<String> {
    let target = match landing {
        Landing::Window(id) => Target::from(desk.window(ctx, &id).await),
        Landing::Active => Target::from(desk.active(ctx).await),
        Landing::Pointer => match desk.pointer(ctx).await {
            Ok(Some(id)) => Target::from(desk.window(ctx, &id).await),
            _ => Target::Unknown,
        },
        Landing::Unknown => Target::Unknown,
    };
    let active = if target == Target::Unknown { Target::from(desk.active(ctx).await) } else { Target::Unknown };
    if let Some(why) = refusal(&target, &active, desk.confirm_open()) {
        return Some(why.to_string());
    }
    // Only a waiting card: its own words (workflows.md section 30.8).
    if target == Target::Unknown {
        return desk.standing_cards().first().map(|id| card_refusal(id));
    }
    None
}

#[cfg(test)]
pub mod fake;

#[cfg(test)]
mod tests {
    use super::*;

    fn w(class: &str, title: &str) -> Focused {
        Focused { class: class.into(), title: title.into(), pid: 7 }
    }

    #[test]
    fn kagents_window_is_its_class_or_a_browser_showing_its_page() {
        assert!(is_kagent(&w("kagent-app", "KAgent")));
        assert!(is_kagent(&w("Kagent-window", "")));
        assert!(is_kagent(&w("Brave-browser", "KAgent - Brave")));
        assert!(is_kagent(&w("Google-chrome", "KAgent")));
        assert!(is_kagent(&w("firefox", "KAgent \u{2014} Mozilla Firefox")));
        assert!(!is_kagent(&w("jetbrains-idea", "KAgent - main.rs")), "an editor with the project open is not KAgent's window");
        assert!(!is_kagent(&w("Brave-browser", "KAgent issues - GitHub - Brave")));
        assert!(!is_kagent(&w("konsole", "kagent : bash")));
    }

    #[test]
    fn an_unknown_landing_is_refused_while_kagent_is_active_or_the_confirmation_is_open() {
        let own = Target::Window(w("kagent-app", "KAgent"));
        let other = Target::Window(w("konsole", "bash"));
        assert_eq!(refusal(&own, &Target::Unknown, false), Some(REFUSED));
        assert_eq!(refusal(&other, &own, true), None, "a known window that is not KAgent's takes the input");
        assert_eq!(refusal(&Target::Unknown, &own, false), Some(REFUSED_UNKNOWN));
        assert_eq!(refusal(&Target::Unknown, &other, true), Some(REFUSED_UNKNOWN));
        assert_eq!(refusal(&Target::Unknown, &Target::Unknown, true), Some(REFUSED_UNKNOWN));
        assert_eq!(refusal(&Target::Unknown, &other, false), None);
        assert_eq!(Target::from(Ok(Some(w("", " ")))), Target::Unknown, "a window without class and title is not known");
    }

    #[test]
    fn the_pointers_window_is_read_from_xdotool() {
        assert_eq!(parse_pointer_window("X=10\nY=20\nSCREEN=0\nWINDOW=88080391\n").as_deref(), Some("88080391"));
        assert_eq!(parse_pointer_window("X=10\nY=20\nSCREEN=0\nWINDOW=0\n"), None);
        assert_eq!(parse_pointer_window("nonsense"), None);
    }

    /// Second security review, 7: two pages each with a confirmation open; closing one keeps the other; each lapses on its own.
    #[test]
    fn each_open_confirmation_is_its_own_and_closing_one_keeps_the_other() {
        let mut o = Openers::default();
        o.set("page-a", true, 0);
        o.set("page-b", true, 50_000);
        o.set("page-a", false, 60_000);
        assert!(o.open(60_000), "page b is still open");
        assert!(o.open(169_999) && !o.open(170_000), "page b lapses 120 s after its last word");
        o.set("page-b", false, 1_000);
        assert!(!o.open(1_000));
        o.set("page-c", false, 0);
        assert!(!o.open(0), "a close of an id that was never open opens nothing");
    }
}
