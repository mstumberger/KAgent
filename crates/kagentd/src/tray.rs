//! Tray icon (StatusNotifierItem: KDE natively, GNOME with the AppIndicator
//! extension). KAgent lives here: left click shows/hides its window, middle click mutes,
//! scroll changes the voice volume, the menu switches widget / full window / hidden and
//! controls voice. The icon is drawn here and shows the state at a glance: grey idle,
//! green pulsing listening, red mic muted, blue speaking, orange error, with a dot when
//! alerts are open. Always `Active`, so Plasma never tucks it into the overflow.
//! Menu callbacks are synchronous: they queue an `Action` for one task.

use std::sync::Arc;
use std::time::Duration;

use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{MenuItem, TrayMethods};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::appwin::Mode;
use crate::AppState;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Toggle,
    Window(Mode),
    OpenAlerts,
    Listen,
    StopListening,
    ToggleMute,
    Volume(f64),
    VolumeStep(f64),
    StopAll,
    Permission(kagent_core::permission::PermissionMode),
    Quit,
}

mod view;
pub use view::{draw_icon, Look, Tracking, View, VOLUMES};

struct KTray {
    view: View,
    tx: mpsc::UnboundedSender<Action>,
}

impl KTray {
    fn send(&self, a: Action) {
        let _ = self.tx.send(a);
    }
}

impl ksni::Tray for KTray {
    fn id(&self) -> String {
        "kagent".into()
    }
    fn title(&self) -> String {
        "KAgent".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let alerts = self.view.alerts > 0;
        [16, 22, 32, 48].iter().map(|s| draw_icon(self.view.look(), self.view.pulse, alerts, *s)).collect()
    }
    fn status(&self) -> ksni::Status {
        // Passive items go to Plasma's hidden overflow: KAgent must stay visible.
        ksni::Status::Active
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: self.view.tooltip(), ..Default::default() }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(Action::Toggle);
    }
    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        self.send(Action::ToggleMute);
    }
    fn scroll(&mut self, delta: i32, _o: ksni::Orientation) {
        self.send(Action::VolumeStep(if delta > 0 { -0.05 } else { 0.05 }));
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let v = &self.view;
        let mode_idx = match v.mode {
            Mode::Compact => 0,
            Mode::Full => 1,
            Mode::Hidden => 2,
        };
        let mut items: Vec<MenuItem<Self>> = vec![
            RadioGroup {
                selected: mode_idx,
                select: Box::new(|t: &mut Self, i| t.send(Action::Window([Mode::Compact, Mode::Full, Mode::Hidden][i.min(2)]))),
                options: vec![
                    RadioItem { label: "Widget (small, always on top)".into(), ..Default::default() },
                    RadioItem { label: "Full window".into(), ..Default::default() },
                    RadioItem { label: "Only in tray".into(), ..Default::default() },
                ],
            }
            .into(),
            MenuItem::Separator,
        ];
        if v.listening() {
            items.push(StandardItem { label: "Stop listening".into(), icon_name: "media-playback-stop".into(), activate: Box::new(|t: &mut Self| t.send(Action::StopListening)), ..Default::default() }.into());
        } else {
            items.push(StandardItem { label: "Listen".into(), icon_name: "audio-input-microphone".into(), activate: Box::new(|t: &mut Self| t.send(Action::Listen)), ..Default::default() }.into());
        }
        items.push(CheckmarkItem { label: "Mute microphone".into(), checked: v.muted, enabled: v.listening(), activate: Box::new(|t: &mut Self| t.send(Action::ToggleMute)), ..Default::default() }.into());
        items.push(
            SubMenu {
                label: format!("Voice volume ({}%)", (v.volume * 100.0).round()),
                icon_name: "audio-volume-medium".into(),
                submenu: vec![RadioGroup {
                    selected: v.volume_index(),
                    select: Box::new(|t: &mut Self, i| t.send(Action::Volume(VOLUMES[i.min(VOLUMES.len() - 1)]))),
                    options: VOLUMES.iter().map(|x| RadioItem { label: format!("{}%", (x * 100.0) as u32), ..Default::default() }).collect(),
                }
                .into()],
                ..Default::default()
            }
            .into(),
        );
        items.push(MenuItem::Separator);
        {
            use kagent_core::permission::PermissionMode as P;
            const LEVELS: [(P, &str); 4] = [(P::ReadOnly, "Read-only"), (P::Ask, "Ask before changes"), (P::Trusted, "Trusted"), (P::Full, "Full control (only root asks)")];
            let cur = LEVELS.iter().position(|(p, _)| *p == v.permission).unwrap_or(1);
            items.push(
                SubMenu {
                    label: format!("Permission: {}", LEVELS[cur].1),
                    icon_name: "security-medium".into(),
                    submenu: vec![RadioGroup {
                        selected: cur,
                        select: Box::new(|t: &mut Self, i| t.send(Action::Permission(LEVELS[i.min(3)].0))),
                        options: LEVELS.iter().map(|(_, l)| RadioItem { label: (*l).into(), ..Default::default() }).collect(),
                    }
                    .into()],
                    ..Default::default()
                }
                .into(),
            );
        }
        items.push(StandardItem { label: if v.alerts > 0 { format!("Alerts ({})", v.alerts) } else { "Alerts".into() }, icon_name: "dialog-warning".into(), activate: Box::new(|t: &mut Self| t.send(Action::OpenAlerts)), ..Default::default() }.into());
        items.push(StandardItem { label: "Stop all tasks".into(), icon_name: "process-stop".into(), activate: Box::new(|t: &mut Self| t.send(Action::StopAll)), ..Default::default() }.into());
        items.push(MenuItem::Separator);
        items.push(StandardItem { label: "Quit KAgent".into(), icon_name: "application-exit".into(), activate: Box::new(|t: &mut Self| t.send(Action::Quit)), ..Default::default() }.into());
        items
    }
}

fn layout(mode: Mode) -> Value {
    json!({"mode": if mode == Mode::Compact { "compact" } else { "full" }})
}

/// Switch the app window and tell the page which layout to show.
pub async fn set_window(st: &AppState, mode: Mode) {
    set_window_with(st, mode, None).await;
}

/// `set_window` with more in the address of a window that is started (`appwin::set_mode_with`).
pub async fn set_window_with(st: &AppState, mode: Mode, extra: Option<&str>) {
    let _one_at_a_time = st.windows.switching().await;
    if let Err(e) = st.windows.set_mode_with(mode, extra).await {
        tracing::warn!("window: {e}");
        return;
    }
    if mode != Mode::Hidden {
        st.ui.command("layout", layout(mode));
        // The window was kept invisible for this switch: show it when the page says it painted the layout (shell.md section 10.8).
        st.windows.spawn_show();
    }
}

/// The window's toggle, one switch at a time.
async fn toggled(st: &Arc<AppState>) -> Result<Mode, String> {
    let _one_at_a_time = st.windows.switching().await;
    st.windows.toggle().await
}

async fn run_action(st: &Arc<AppState>, a: Action) {
    let voice = st.ui.voice();
    match a {
        Action::Toggle => match toggled(st).await {
            Ok(m) if m != Mode::Hidden => {
                st.ui.command("layout", layout(m));
                st.windows.spawn_show();
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("tray: {e}"),
        },
        Action::Window(m) => set_window(st, m).await,
        Action::OpenAlerts => {
            set_window(st, Mode::Full).await;
            st.ui.command("show", json!({"view": "alerts"}));
        }
        Action::Listen => match crate::audio::tray::listen(st).await {
            // The daemon's own audio started (or said why not): no window, no page.
            crate::audio::tray::ListenPlan::Daemon => {}
            crate::audio::tray::ListenPlan::Page => {
                st.ui.command("voice_start", json!({"target": "app"}));
            }
            crate::audio::tray::ListenPlan::Window => {
                // Not running: start as the widget and listen right away, by a marker of the daemon's own
                // (voice.md section 14.3): the address holds no flag that could start the microphone.
                let marker = st.listen_start.issue_manual(std::time::Instant::now());
                set_window_with(st, Mode::Compact, Some(&format!("listen={marker}"))).await;
            }
        },
        Action::StopListening => {
            crate::audio::tray::stop(st);
            st.ui.command("voice_stop", json!({}));
        }
        Action::ToggleMute => {
            if !crate::audio::tray::toggle_mute(st) {
                st.ui.command("mute_toggle", json!({}));
            }
        }
        Action::Volume(v) => {
            st.ui.command("volume", json!({"value": v}));
        }
        Action::VolumeStep(d) => {
            let cur = voice.get("volume").and_then(Value::as_f64).unwrap_or(0.6);
            st.ui.command("volume", json!({"value": (cur + d).clamp(0.0, 1.0)}));
        }
        Action::StopAll => {
            let n = st.agent.stop_all().await;
            st.screen_watch.stop();
            st.tasks.stop_kind(crate::tasks::store::KIND_HEALTH);
            st.tasks.stop_kind(crate::tasks::store::KIND_SELF);
            tracing::info!("tray: stop all ({n} cancelled)");
            crate::audio::tray::stop(st);
            st.ui.command("voice_stop", json!({}));
        }
        Action::Permission(mode) => {
            let settings = {
                let mut s = st.settings.write().unwrap();
                s.permission_mode = mode;
                st.agent.permissions().set_mode(s.permission_mode);
                if let Err(e) = s.save(&crate::paths::Paths::resolve().settings()) {
                    tracing::warn!("tray: could not save settings: {e:#}");
                }
                tracing::info!("tray: permission mode -> {:?}", s.permission_mode);
                s.clone()
            };
            let _ = st.events.send(kagent_core::protocol::AgentEvent::SettingsChanged { settings: serde_json::to_value(&settings).unwrap_or(Value::Null) });
        }
        Action::Quit => {
            tracing::info!("tray: quit");
            // The window ends first: without the daemon nothing could close it (footprint.md section 8.1).
            st.windows.close_for_quit().await;
            // Same path as a service stop: SIGTERM -> graceful shutdown + audit stop record.
            let _ = kagent_core::footprint::tokio_command("kill").args(["-TERM", &std::process::id().to_string()]).status().await;
        }
    }
}

/// Start the tray; returns false when there is no tray host (e.g. GNOME without the
/// AppIndicator extension) or it is disabled (`KAGENT_NO_TRAY`, or any daemon under `KAGENT_HOME`: a test's icon
/// next to the owner's, with a Quit of its own, is one click away from the wrong one; `instance.rs`).
pub async fn start(st: Arc<AppState>) -> bool {
    if !crate::instance::tray_wanted(crate::instance::second(), std::env::var_os("KAGENT_NO_TRAY").is_some()) {
        return false;
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    let tray = KTray { view: View::default(), tx };
    let handle = match tray.spawn().await {
        Ok(h) => h,
        Err(e) => {
            tracing::info!("no tray icon: {e} (GNOME needs the AppIndicator extension)");
            return false;
        }
    };
    let st2 = st.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(700));
        let mut pulse = false;
        loop {
            tokio::select! {
                a = rx.recv() => match a {
                    Some(a) => run_action(&st2, a).await,
                    None => break,
                },
                _ = tick.tick() => pulse = !pulse,
            }
            let voice = st2.ui.voice();
            let (voice_status, voice_muted, daemon) = crate::audio::tray::merged(voice.get("status").and_then(Value::as_str).unwrap_or(""), voice.get("muted").and_then(Value::as_bool).unwrap_or(false), &st2.voice_audio.state());
            let speaking = st2.levels.snapshot(u64::MAX).get("state").and_then(Value::as_str) == Some("speaking");
            let mut view = View {
                voice: voice_status,
                muted: voice_muted,
                daemon,
                speaking,
                volume: voice.get("volume").and_then(Value::as_f64).unwrap_or(0.6),
                alerts: st2.alerts.open_count(),
                mode: *st2.windows.mode.lock().unwrap(),
                full: st2.settings.read().unwrap().permission_mode == kagent_core::permission::PermissionMode::Full,
                permission: st2.settings.read().unwrap().permission_mode,
                pulse: false,
                at_login: st2.listen_start.at_login(),
                tracker: Tracking::from(&st2.tracker.state()),
                hint: st2.tracker.hint().unwrap_or_default(),
            };
            // Only the listening look animates; other states repaint only on change.
            view.pulse = pulse && view.look() == Look::Listening;
            handle.update(|t| if t.view != view { t.view = view }).await;
        }
    });
    tracing::info!("tray icon ready");
    true
}

#[cfg(test)]
mod tests;
