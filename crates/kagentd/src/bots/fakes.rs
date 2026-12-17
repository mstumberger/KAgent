//! Fakes for the tests of the bots module: Telegram and the agent as the bot sees them,
//! and a clock a test moves by hand. Nothing here waits for a wall clock: what the bot
//! asks for is recorded, a test waits for a record to appear (for 5 s at most, so a test
//! that hangs fails), and a sleep returns at once unless the test holds it.

use std::collections::VecDeque;
use std::pin::Pin;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::sync::{watch, Notify};

use super::telegram_api::{ApiError, CallbackQuery, Chat, Clock, Keyboard, Markup, Message, RemoteFile, TelegramApi, Update, User};

/// Never longer than this does a test wait for something the bot should have done.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// One message the bot sent, or one edit of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// The id of the message that was sent, or of the one that was edited.
    pub id: i64,
    pub chat: i64,
    /// The message that was edited; `None` for a new message.
    pub edit: Option<i64>,
    pub text: String,
    pub markup: Markup,
    pub keyboard: Option<Keyboard>,
}

/// Telegram as the bot sees it: everything it is asked is recorded, and it answers as
/// if all went well, unless a script says otherwise.
#[derive(Default)]
pub struct FakeApi {
    pub sent: Mutex<Vec<Sent>>,
    /// What `getUpdates` answers, call by call. With nothing waiting, a call waits
    /// for `push`: the poller of a test never spins.
    pub updates: Mutex<VecDeque<Result<Vec<Update>, ApiError>>>,
    /// What `getMe` answers; `None`: a bot named `kagent_bot`.
    pub me: Mutex<Option<Result<User, ApiError>>>,
    /// What `getFile` answers, and what `download` then gives.
    pub file: Mutex<(String, Vec<u8>)>,
    /// The paths `download` was asked for.
    pub downloads: Mutex<Vec<String>>,
    /// The file ids `getFile` was asked for.
    pub file_requests: Mutex<Vec<String>>,
    pub answered: Mutex<Vec<(String, Option<String>)>>,
    /// The chats the bot was told to leave.
    pub left: Mutex<Vec<i64>>,
    /// What `setMyCommands` was given: (chat, command names).
    pub commands: Mutex<Vec<(i64, Vec<String>)>>,
    /// The offset of every `getUpdates` call.
    pub offsets: Mutex<Vec<Option<i64>>>,
    /// The pins: (chat, message, true for a pin and false for an unpin), in order.
    pub pins: Mutex<Vec<(i64, i64, bool)>>,
    /// Pinning is refused as Telegram refuses it without the right.
    pub refuse_pin: AtomicBool,
    /// The next this many unpins are refused (a network error, a limit); how many unpins were asked in all.
    pub fail_unpins: AtomicU32,
    pub unpin_calls: AtomicU32,
    /// The voice notes the bot sent: (chat, the size of the file, its type).
    pub voices: Mutex<Vec<(i64, usize, String)>>,
    /// The files the owner sent from the page: (chat, field, name, type, the size of the file).
    pub files: Mutex<Vec<FileRow>>,
    /// The next voice note is refused as Telegram refuses a file it cannot take.
    pub refuse_voice: AtomicBool,
    /// The next message in HTML is refused as Telegram refuses text it cannot parse.
    pub refuse_html_once: AtomicBool,
    ids: AtomicI64,
    pushed: Notify,
    count: watch::Sender<usize>,
}

impl FakeApi {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { ids: AtomicI64::new(100), count: watch::Sender::new(0), ..Default::default() })
    }

    fn next(&self) -> Message {
        Message { message_id: self.ids.fetch_add(1, Ordering::SeqCst), chat: Chat { id: 0, ..Default::default() }, ..Default::default() }
    }

    fn record(&self, mut sent: Sent) -> Message {
        let message = self.next();
        sent.id = sent.edit.unwrap_or(message.message_id);
        self.sent.lock().unwrap().push(sent);
        self.count.send_modify(|n| *n += 1);
        message
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.sent.lock().unwrap().clone()
    }

    /// Every text the chat was shown, in order.
    pub fn texts(&self) -> Vec<String> {
        self.sent().into_iter().map(|s| s.text).collect()
    }

    /// The id of the last message the fake gave out (the next one is higher).
    pub fn last_id(&self) -> i64 {
        self.ids.load(Ordering::SeqCst) - 1
    }

    /// Hand the poller this answer of `getUpdates`.
    pub fn push(&self, answer: Result<Vec<Update>, ApiError>) {
        self.updates.lock().unwrap().push_back(answer);
        self.pushed.notify_one();
    }

    pub fn update(&self, update: Update) {
        self.push(Ok(vec![update]));
    }

    /// Wait until a message or an edit meets `what`; false when none does for 5 s.
    pub async fn until(&self, what: impl Fn(&Sent) -> bool) -> bool {
        let mut count = self.count.subscribe();
        tokio::time::timeout(PATIENCE, async {
            loop {
                if self.sent.lock().unwrap().iter().any(&what) {
                    return true;
                }
                if count.changed().await.is_err() {
                    return false;
                }
            }
        })
        .await
        .unwrap_or(false)
    }
}

#[async_trait]
impl TelegramApi for FakeApi {
    async fn get_me(&self) -> Result<User, ApiError> {
        self.me.lock().unwrap().clone().unwrap_or_else(|| Ok(bot()))
    }

    async fn get_updates(&self, offset: Option<i64>, _timeout_sec: u32) -> Result<Vec<Update>, ApiError> {
        self.offsets.lock().unwrap().push(offset);
        loop {
            // Taken and returned in one step: a call dropped in between loses nothing.
            if let Some(answer) = self.updates.lock().unwrap().pop_front() {
                return answer;
            }
            self.pushed.notified().await;
        }
    }

    async fn send_message(&self, chat_id: i64, text: &str, markup: Markup, keyboard: Option<Keyboard>) -> Result<Message, ApiError> {
        if markup == Markup::Html && self.refuse_html_once.swap(false, Ordering::SeqCst) {
            return Err(ApiError::Api { status: 400, description: "Bad Request: can't parse entities: Unsupported start tag".into() });
        }
        let mut message = self.record(Sent { id: 0, chat: chat_id, edit: None, text: text.to_string(), markup, keyboard });
        message.chat.id = chat_id;
        Ok(message)
    }

    async fn edit_message_text(&self, chat_id: i64, message_id: i64, text: &str, markup: Markup, keyboard: Option<Keyboard>) -> Result<Message, ApiError> {
        if markup == Markup::Html && self.refuse_html_once.swap(false, Ordering::SeqCst) {
            return Err(ApiError::Api { status: 400, description: "Bad Request: can't parse entities: Unsupported start tag".into() });
        }
        self.record(Sent { id: 0, chat: chat_id, edit: Some(message_id), text: text.to_string(), markup, keyboard });
        Ok(Message { message_id, chat: Chat { id: chat_id, ..Default::default() }, ..Default::default() })
    }

    async fn answer_callback(&self, callback_id: &str, text: Option<&str>) -> Result<bool, ApiError> {
        self.answered.lock().unwrap().push((callback_id.to_string(), text.map(str::to_string)));
        Ok(true)
    }

    async fn get_file(&self, file_id: &str) -> Result<RemoteFile, ApiError> {
        self.file_requests.lock().unwrap().push(file_id.to_string());
        Ok(RemoteFile { file_path: Some(self.file.lock().unwrap().0.clone()), ..Default::default() })
    }

    async fn download(&self, path: &str) -> Result<Vec<u8>, ApiError> {
        self.downloads.lock().unwrap().push(path.to_string());
        Ok(self.file.lock().unwrap().1.clone())
    }

    async fn leave_chat(&self, chat_id: i64) -> Result<bool, ApiError> {
        self.left.lock().unwrap().push(chat_id);
        Ok(true)
    }

    async fn pin_chat_message(&self, chat_id: i64, message_id: i64) -> Result<bool, ApiError> {
        if self.refuse_pin.load(Ordering::SeqCst) {
            return Err(ApiError::Api { status: 400, description: "Bad Request: not enough rights to pin a message".into() });
        }
        self.pins.lock().unwrap().push((chat_id, message_id, true));
        Ok(true)
    }

    async fn unpin_chat_message(&self, chat_id: i64, message_id: i64) -> Result<bool, ApiError> {
        self.unpin_calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_unpins.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
            return Err(ApiError::Api { status: 429, description: "Too Many Requests: retry later".into() });
        }
        self.pins.lock().unwrap().push((chat_id, message_id, false));
        Ok(true)
    }

    async fn send_voice(&self, chat_id: i64, audio: Vec<u8>, mime: &str) -> Result<Message, ApiError> {
        if self.refuse_voice.swap(false, Ordering::SeqCst) {
            return Err(ApiError::Api { status: 400, description: "Bad Request: wrong file type".into() });
        }
        self.voices.lock().unwrap().push((chat_id, audio.len(), mime.to_string()));
        Ok(self.next())
    }

    async fn send_file(&self, chat_id: i64, field: &str, name: &str, mime: &str, bytes: Vec<u8>) -> Result<Message, ApiError> {
        self.files.lock().unwrap().push((chat_id, field.into(), name.into(), mime.into(), bytes.len()));
        Ok(self.next())
    }

    async fn set_my_commands(&self, chat_id: i64, commands: &[(&str, &str)]) -> Result<bool, ApiError> {
        self.commands.lock().unwrap().push((chat_id, commands.iter().map(|(c, _)| c.to_string()).collect()));
        Ok(true)
    }
}

/// The account of the private chat `id` (in a private chat the chat's id is the user's id); the owner's is 42.
pub fn user(id: i64) -> User {
    User { id, is_bot: false, first_name: "Marko".into(), username: Some(format!("user{id}")) }
}

/// The bot itself, as `getMe` answers when nothing is scripted.
pub fn bot() -> User {
    User { id: 1, is_bot: true, first_name: "KAgent".into(), username: Some("kagent_bot".into()) }
}

/// A text message of `chat`, as Telegram sends it.
pub fn text(update_id: i64, chat: i64, text: &str) -> Update {
    Update {
        update_id,
        message: Some(Message { message_id: update_id + 500, from: Some(user(chat)), chat: Chat { id: chat, kind: "private".into(), ..Default::default() }, date: 1700000000, text: Some(text.into()), ..Default::default() }),
        ..Default::default()
    }
}

/// A voice note of `chat`.
pub fn voice(update_id: i64, chat: i64, file_id: &str) -> Update {
    let mut update = text(update_id, chat, "");
    let message = update.message.as_mut().unwrap();
    message.text = None;
    message.voice = Some(super::telegram_api::Voice { file_id: file_id.into(), duration: 4, mime_type: Some("audio/ogg".into()), file_size: Some(1234) });
    update
}

/// An audio file of `chat` (`audio`), as Telegram's JSON has it. From documentation, not recorded.
pub fn audio(update_id: i64, chat: i64, file_id: &str, mime: Option<&str>, name: Option<&str>) -> Update {
    let mut update = text(update_id, chat, "");
    let message = update.message.as_mut().unwrap();
    message.text = None;
    message.audio = Some(super::telegram_api::Audio { file_id: file_id.into(), duration: 90, mime_type: mime.map(String::from), file_name: name.map(String::from), file_size: Some(900_000) });
    update
}

/// A document of `chat` with the type `mime`, as Telegram's JSON has it. From documentation, not recorded.
pub fn document(update_id: i64, chat: i64, file_id: &str, mime: &str, name: &str) -> Update {
    let mut update = text(update_id, chat, "");
    let message = update.message.as_mut().unwrap();
    message.text = None;
    message.other.insert("document".into(), serde_json::json!({"file_id": file_id, "file_unique_id": "u", "file_name": name, "mime_type": mime, "file_size": 5000}));
    update
}

/// A press on a button under `message` of `chat`.
pub fn press(update_id: i64, chat: i64, message: i64, data: &str) -> Update {
    Update {
        update_id,
        callback_query: Some(CallbackQuery {
            id: format!("cb{update_id}"),
            from: Some(user(chat)),
            message: Some(Message { message_id: message, chat: Chat { id: chat, kind: "private".into(), ..Default::default() }, date: 1700000000, ..Default::default() }),
            data: Some(data.into()),
        }),
        ..Default::default()
    }
}

/// The `callback_data` of the button labelled `label` in `keyboard`.
pub fn data(keyboard: &Keyboard, label: &str) -> Option<String> {
    keyboard.0.iter().flatten().find(|button| button.text == label).map(|button| button.callback_data.clone())
}

/// The `callback_data` of the button `label` of the last message or edit that has a keyboard.
pub fn last_data(api: &FakeApi, label: &str) -> Option<String> {
    api.sent().iter().rev().find_map(|s| s.keyboard.as_ref().and_then(|k| data(k, label)))
}

/// Wait until `what` holds; false when it does not for 5 s. For what is not a message
/// (the offset of the poller, a call on the agent).
pub async fn eventually(mut what: impl FnMut() -> bool) -> bool {
    tokio::time::timeout(PATIENCE, async {
        while !what() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .is_ok()
}

/// The clock of a test: `now` moves by `advance` and by every sleep. A sleep returns at
/// once, and is recorded, unless the test holds sleeps: then each one waits for `release`.
pub struct GateClock {
    now: Mutex<Instant>,
    sleeps: Mutex<Vec<Duration>>,
    hold: AtomicBool,
    released: watch::Sender<u64>,
}

impl GateClock {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { now: Mutex::new(Instant::now()), sleeps: Mutex::new(Vec::new()), hold: AtomicBool::new(false), released: watch::Sender::new(0) })
    }

    pub fn advance(&self, by: Duration) {
        *self.now.lock().unwrap() += by;
    }

    /// How long the bot asked to wait, each time.
    pub fn sleeps(&self) -> Vec<Duration> {
        self.sleeps.lock().unwrap().clone()
    }

    /// From now on every sleep waits until `release`.
    pub fn hold(&self, yes: bool) {
        self.hold.store(yes, Ordering::SeqCst);
    }

    /// Let the sleeps that wait go on.
    pub fn release(&self) {
        self.released.send_modify(|n| *n += 1);
    }
}

#[async_trait]
impl Clock for GateClock {
    fn now(&self) -> Instant {
        *self.now.lock().unwrap()
    }

    async fn sleep(&self, wait: Duration) {
        let mut released = self.released.subscribe();
        let before = *released.borrow();
        self.sleeps.lock().unwrap().push(wait);
        if self.hold.load(Ordering::SeqCst) {
            while *released.borrow_and_update() <= before {
                if released.changed().await.is_err() {
                    break;
                }
            }
        }
        self.advance(wait);
    }

    async fn within(&self, _wait: Duration, future: Pin<Box<dyn Future<Output = ()> + Send + 'static>>) -> bool {
        future.await;
        true
    }
}

mod agent;
pub use agent::*;

/// A file the fake bot was sent: chat, name, path, caption, bytes.
type FileRow = (i64, String, String, String, usize);
