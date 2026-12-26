//! The tray's look and view: the state it shows, the volumes and the drawn icon, moved from tray.rs.

use crate::appwin::Mode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Idle,
    Listening,
    Speaking,
    Muted,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub voice: String,
    pub muted: bool,
    pub speaking: bool,
    pub volume: f64,
    pub alerts: usize,
    pub mode: Mode,
    pub full: bool,
    pub permission: kagent_core::permission::PermissionMode,
    /// Animation phase for the listening pulse.
    pub pulse: bool,
    /// The session was started by Listen on start (voice.md section 14.4).
    pub at_login: bool,
    /// The time tracker: it records, or it is paused (time-tracker.md section 1, P14).
    pub tracker: Tracking,
    /// A quiet hint of the time tracker (the eyes reminder), for a little while.
    pub hint: String,
    /// The session is the daemon's own (`voice.audio = daemon`, voice-audio.md): the microphone is KAgent's, with or without a window.
    pub daemon: bool,
}

/// What the tray says of the time tracker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tracking {
    #[default]
    Off,
    Recording,
    Paused,
}

impl From<&crate::tracker::engine::State> for Tracking {
    fn from(s: &crate::tracker::engine::State) -> Self {
        use crate::tracker::engine::State;
        match s {
            State::Recording | State::NoWindow | State::Idle | State::Locked => Self::Recording,
            State::Paused => Self::Paused,
            _ => Self::Off,
        }
    }
}

impl Default for View {
    fn default() -> Self {
        Self { voice: String::new(), muted: false, speaking: false, volume: 0.6, alerts: 0, mode: Mode::Hidden, full: false, permission: Default::default(), pulse: false, at_login: false, tracker: Tracking::Off, hint: String::new(), daemon: false }
    }
}

pub const VOLUMES: [f64; 5] = [0.2, 0.4, 0.6, 0.8, 1.0];

impl View {
    pub fn listening(&self) -> bool {
        !matches!(self.voice.as_str(), "" | "idle" | "error")
    }
    pub fn look(&self) -> Look {
        if self.voice == "error" {
            Look::Error
        } else if !self.listening() {
            Look::Idle
        } else if self.muted {
            Look::Muted
        } else if self.speaking {
            Look::Speaking
        } else {
            Look::Listening
        }
    }
    pub fn tooltip(&self) -> String {
        let v = match self.look() {
            Look::Idle => "not listening (right click: Listen)".to_string(),
            Look::Listening if self.daemon && self.mode == Mode::Hidden => "microphone on (no window)".to_string(),
            Look::Listening if self.daemon => "listening (KAgent's own microphone)".to_string(),
            Look::Listening if self.at_login => "listening (started at login)".to_string(),
            Look::Listening => format!("listening ({}% volume)", (self.volume * 100.0).round()),
            Look::Speaking => "speaking".into(),
            Look::Muted => "mic muted".into(),
            Look::Error => "voice error".into(),
        };
        let mut t = format!("KAgent: {v}");
        if self.full {
            t.push_str(", full control");
        }
        if self.alerts > 0 {
            t.push_str(&format!(", {} open alerts", self.alerts));
        }
        match self.tracker {
            Tracking::Recording => t.push_str(", tracking time"),
            Tracking::Paused => t.push_str(", time tracking paused"),
            Tracking::Off => {}
        }
        if !self.hint.is_empty() {
            t.push_str(&format!(". {}", self.hint));
        }
        t
    }
    /// Index of the volume radio closest to the current volume.
    pub fn volume_index(&self) -> usize {
        VOLUMES.iter().enumerate().min_by(|a, b| (a.1 - self.volume).abs().total_cmp(&(b.1 - self.volume).abs())).map(|(i, _)| i).unwrap_or(2)
    }
}

/// Draw the tray icon: a filled orb in the state colour with a soft glow, a white slash
/// when muted, a thin grey ring when idle, an orange dot when alerts are open.
/// ARGB32, network byte order.
pub fn draw_icon(look: Look, pulse: bool, alerts: bool, size: i32) -> ksni::Icon {
    let (r, g, b) = match look {
        Look::Idle => (0x8b, 0x94, 0x9e),
        Look::Listening => (0x3f, 0xb9, 0x50),
        Look::Speaking => (0x58, 0xa6, 0xff),
        Look::Muted => (0xf8, 0x51, 0x49),
        Look::Error => (0xd2, 0x99, 0x22),
    };
    let n = size as f32;
    let c = (n - 1.0) / 2.0;
    let core = n * if look == Look::Listening && pulse { 0.40 } else { 0.34 };
    let ring = n * 0.48;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 - c, y as f32 - c);
            let d = (dx * dx + dy * dy).sqrt();
            let idle = look == Look::Idle;
            let mut a = if idle {
                // Idle: a ring with a small dot, quiet but visible on any panel.
                if (d <= ring && d >= ring - n * 0.10) || d <= n * 0.14 { 230.0 } else { 0.0 }
            } else if d <= core {
                255.0
            } else if d <= ring {
                120.0 * (1.0 - (d - core) / (ring - core))
            } else {
                0.0
            };
            let (mut pr, mut pg, mut pb) = (r, g, b);
            if !idle && d <= core && ((dx + n * 0.12).powi(2) + (dy + n * 0.12).powi(2)).sqrt() < n * 0.10 {
                (pr, pg, pb) = (255, 255, 255); // highlight
            }
            if look == Look::Muted && d <= ring && (dx - dy).abs() < n * 0.07 {
                (pr, pg, pb) = (255, 255, 255);
                a = 255.0;
            }
            if alerts && ((x as f32 - (n - n * 0.17)).powi(2) + (y as f32 - n * 0.17).powi(2)).sqrt() <= n * 0.16 {
                (pr, pg, pb) = (0xf0, 0x88, 0x3e);
                a = 255.0;
            }
            data.extend_from_slice(&[a.clamp(0.0, 255.0) as u8, pr, pg, pb]);
        }
    }
    ksni::Icon { width: size, height: size, data }
}
