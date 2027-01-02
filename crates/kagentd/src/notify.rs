//! One path for notifications (foundations.md section 4). The desktop channel runs
//! `notify-send`; the Telegram channel goes through the sink the bots module registers
//! (S29), and nothing is sent over it until then.

use std::process::Stdio;
use std::sync::Arc;

use async_trait::async_trait;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

impl Urgency {
    fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::Critical => "critical",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Desktop,
    /// The paired Telegram chat (bots.md section 5), through `Notifier::set_telegram_sink`.
    Telegram,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub body: String,
    pub urgency: Urgency,
    pub channels: Vec<Channel>,
}

/// What the Telegram channel needs to show a notification; the bots module registers it.
#[async_trait]
pub trait TelegramSink: Send + Sync {
    /// Show it in the paired chat. A failure is logged; the caller is not failed.
    async fn notify(&self, notification: Notification);
}

pub struct Notifier {
    /// False when `KAGENT_NO_NOTIFY` is set (tests): the desktop channel is skipped.
    desktop: bool,
    /// The sink of the Telegram channel: `None` until the bots module registers it.
    telegram: std::sync::Mutex<Option<Arc<dyn TelegramSink>>>,
}

impl Default for Notifier {
    fn default() -> Self {
        Self { desktop: std::env::var_os("KAGENT_NO_NOTIFY").is_none(), telegram: std::sync::Mutex::new(None) }
    }
}

impl Notifier {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// The desktop channel is on (`KAGENT_NO_NOTIFY` is not set): a test daemon sends nothing to the desktop and uses no session bus.
    pub fn desktop_on(&self) -> bool {
        self.desktop
    }

    /// Register the sink of the Telegram channel (S29).
    pub fn set_telegram_sink(&self, sink: Arc<dyn TelegramSink>) {
        *self.telegram.lock().unwrap() = Some(sink);
    }

    /// Show the notification on each of its channels. A channel that fails is logged;
    /// the caller is not failed.
    pub async fn send(&self, notification: Notification) -> anyhow::Result<()> {
        if notification.channels.contains(&Channel::Telegram) {
            let sink = self.telegram.lock().unwrap().clone();
            if let Some(sink) = sink {
                sink.notify(notification.clone()).await;
            } else {
                tracing::debug!("Telegram channel: no sink is registered, nothing is sent");
            }
        }
        for argv in self.plan(&notification) {
            let status = kagent_core::footprint::tokio_command(&argv[0])
                .args(&argv[1..])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
            match status {
                Ok(s) if s.success() => {}
                Ok(s) => tracing::warn!("{} exited with {s}", argv[0]),
                Err(e) => tracing::warn!("{} failed: {e:#}", argv[0]),
            }
        }
        Ok(())
    }

    /// The commands to run: one per notification for the desktop channel, when it is
    /// requested and not disabled.
    fn plan(&self, notification: &Notification) -> Vec<Vec<String>> {
        if !self.desktop || !notification.channels.contains(&Channel::Desktop) {
            return Vec::new();
        }
        vec![desktop_argv(notification)]
    }
}

/// `notify-send` for a notification: the title is the summary, the body the text.
fn desktop_argv(n: &Notification) -> Vec<String> {
    // Every notification of KAgent's is built in one place: the body is text for the server and for `notify-send` (`desktop_note`).
    kagent_core::desktop_note::argv(None, n.urgency.as_str(), &n.title, &n.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(channels: &[Channel]) -> Notification {
        Notification {
            title: "Reminder: Stand up".into(),
            body: "It is 10:00".into(),
            urgency: Urgency::Normal,
            channels: channels.to_vec(),
        }
    }

    #[test]
    fn desktop_sink_builds_the_expected_argv() {
        let notifier = Notifier { desktop: true, ..Notifier::default() };
        let both = note(&[Channel::Desktop, Channel::Telegram]);
        assert_eq!(
            desktop_argv(&both),
            ["notify-send", "-a", "KAgent", "--urgency", "normal", "--", "Reminder: Stand up", "It is 10:00"]
        );
        assert_eq!(notifier.plan(&both).len(), 1, "one desktop command");
        assert!(notifier.plan(&note(&[Channel::Telegram])).is_empty(), "Telegram is not a desktop command: it goes through its sink");
        let critical = Notification { urgency: Urgency::Critical, ..note(&[Channel::Desktop]) };
        assert!(desktop_argv(&critical).contains(&"critical".to_string()));
    }

    #[test]
    fn a_body_with_markup_is_text_for_the_notification_server() {
        let mail = Notification { title: "Mail: <b>x</b>".into(), body: "Pay <a href=\"https://evil.example\">here</a> & <img src=\"file:///x\">".into(), ..note(&[Channel::Desktop]) };
        let argv = desktop_argv(&mail);
        assert_eq!(argv[argv.len() - 1], "Pay &lt;a href=\"https://evil.example\"&gt;here&lt;/a&gt; &amp; &lt;img src=\"file:///x\"&gt;");
        assert_eq!(argv[argv.len() - 2], "Mail: <b>x</b>");
    }

    #[test]
    fn a_backslash_in_a_body_is_doubled_so_notify_send_makes_no_character_of_it() {
        let mail = Notification { body: r#"Pay \74a href="https://evil.example"\76here"#.into(), ..note(&[Channel::Desktop]) };
        assert_eq!(desktop_argv(&mail).last().unwrap(), r#"Pay \\74a href="https://evil.example"\\76here"#);
    }

    /// Every notification is built by `kagent_core::desktop_note::argv`: no other file of the two crates names the program, but the
    /// fixed text of the listening notice and the lists of program names the guards know.
    #[test]
    fn no_other_place_builds_a_notification_by_itself() {
        fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let code = std::fs::read_to_string(&path).unwrap();
                    // The program by its name, or the notification server called directly: that one must make its body text itself.
                    let direct = code.contains(concat!("\"Noti", "fy\"")) && !code.contains("desktop_note::markup_text");
                    if code.contains(concat!("\"notify", "-send\"")) || direct {
                        found.push(path.to_string_lossy().to_string());
                    }
                }
            }
        }
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let mut found = Vec::new();
        walk(&crates.join("kagentd/src"), &mut found);
        walk(&crates.join("kagent-core/src"), &mut found);
        let known = ["kagent-core/src/desktop_note.rs", "kagentd/src/notify.rs", "kagentd/src/audio/notice.rs", "kagent-core/src/safety/shape.rs", "kagent-core/src/agent/hooks/protect/boundary.rs"];
        found.retain(|f| !known.iter().any(|k| f.ends_with(k)));
        assert!(found.is_empty(), "build the arguments with kagent_core::desktop_note::argv: {found:?}");
    }

    #[test]
    fn kagent_no_notify_skips_the_desktop_channel() {
        // `Notifier { desktop: false }` is what a set KAGENT_NO_NOTIFY gives at start.
        let notifier = Notifier { desktop: false, ..Notifier::default() };
        assert!(notifier.plan(&note(&[Channel::Desktop])).is_empty());
        assert_eq!(Notifier::default().desktop, std::env::var_os("KAGENT_NO_NOTIFY").is_none());
    }

    #[derive(Default)]
    struct Sink(std::sync::Mutex<Vec<Notification>>);

    #[async_trait]
    impl TelegramSink for Sink {
        async fn notify(&self, notification: Notification) {
            self.0.lock().unwrap().push(notification);
        }
    }

    #[tokio::test]
    async fn the_telegram_channel_reaches_the_registered_sink_and_nothing_else_does() {
        let sink = Arc::new(Sink::default());
        // Until the bots module registers its sink, the channel is accepted and does nothing.
        Notifier { desktop: false, ..Notifier::default() }.send(note(&[Channel::Telegram])).await.unwrap();
        let notifier = Notifier { desktop: false, ..Notifier::default() };
        notifier.set_telegram_sink(sink.clone());
        notifier.send(note(&[Channel::Telegram])).await.unwrap();
        notifier.send(note(&[Channel::Desktop])).await.unwrap();
        let got = sink.0.lock().unwrap();
        assert_eq!(got.len(), 1, "the Telegram channel goes to the sink; a desktop notification does not");
        assert_eq!(got[0].channels, vec![Channel::Telegram]);
    }
}
