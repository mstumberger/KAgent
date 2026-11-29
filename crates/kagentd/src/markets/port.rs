//! What the Telegram bot needs of market watch (bots.md section 11): the two commands and the two buttons of an alert. The bot knows this trait
//! only; `Markets` implements it, so the bot's tests use a fake.

pub trait MarketsPort: Send + Sync {
    /// `/markets`: the watchlist with prices and changes, sealed. The text says so when the feature is off.
    fn watchlist_text(&self) -> String;
    /// `/events`: the latest events by urgency, sealed.
    fn events_text(&self) -> String;
    /// The full evidence of an event, sealed; `None` when it is gone.
    fn details(&self, id: &str) -> Option<String>;
    /// Mute the topics of an event (its assets and tags) for `hours`; what was muted, or `None` when the event is gone.
    fn mute(&self, id: &str, hours: u32) -> Option<String>;
}
