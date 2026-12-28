//! What a model takes and what it makes (media.md section 1): the four kinds, the owner's override, the effective value (owner, then
//! the provider's list, then the shipped rules by id, else text to text) and the roles derived from it.

use serde::{Deserialize, Serialize};

use crate::config::{ModelEntry, DECISION};

/// A kind of content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Medium {
    Text,
    Image,
    Audio,
    Video,
}

impl Medium {
    pub const ALL: [Medium; 4] = [Medium::Text, Medium::Image, Medium::Audio, Medium::Video];

    /// The kind a provider's word names: `text`, `image`, `image/png`, `audio/pcm`, `video/mp4`. Anything else (`file`, `embedding`) is none.
    pub fn of_word(word: &str) -> Option<Self> {
        let head = word.trim().to_lowercase();
        let head = head.split('/').next().unwrap_or("");
        match head {
            "text" => Some(Self::Text),
            "image" => Some(Self::Image),
            "audio" => Some(Self::Audio),
            "video" => Some(Self::Video),
            _ => None,
        }
    }
}

/// The kinds of a list of words, each once, in the order of `Medium::ALL`.
pub fn media_of<'a>(words: impl IntoIterator<Item = &'a str>) -> Vec<Medium> {
    let mut out: Vec<Medium> = words.into_iter().filter_map(Medium::of_word).collect();
    out.sort();
    out.dedup();
    out
}

/// What the owner set in the model dialog: a key left out is not an override.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapabilitiesPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Vec<Medium>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Vec<Medium>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<bool>,
    /// What a call of the model costs, as the owner typed it (media.md section 8.1): not a capability, but it is the owner's word
    /// about the model and is saved with the rest of the dialog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<crate::price::Price>,
    /// What the model's tokens cost, as the owner typed it (spend.md section 1): the first source of a chat model's price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_price: Option<crate::price::TokenPrice>,
}

impl CapabilitiesPatch {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Sorted and without repeats, the way it is kept.
    pub fn normalised(mut self) -> Self {
        for list in [&mut self.input, &mut self.output].into_iter().flatten() {
            list.sort();
            list.dedup();
        }
        self
    }
}

/// Effective capabilities of a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    pub input: Vec<Medium>,
    pub output: Vec<Medium>,
    pub tools: bool,
    pub reasoning: bool,
}

/// Where the input and the output kinds came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Owner,
    List,
    Rules,
}

/// What an id says about a model (the table of `models.md` section 3, with the kinds each name makes). `None`: the id says nothing,
/// the model is text to text. An empty output is a model that makes nothing KAgent can use (an embedding, a robotics model).
pub fn rules_by_id(id: &str) -> Option<(Vec<Medium>, Vec<Medium>)> {
    use Medium::{Audio, Image, Text, Video};
    const LIVE: [&str; 3] = ["-live", "native-audio", "realtime"];
    let id = id.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| id.contains(w));
    Some(if has(&LIVE) {
        (vec![Text, Audio], vec![Text, Audio])
    } else if has(&["gemini-omni"]) {
        // Gemini Omni Flash makes video from text and reference images (media.md section 9.4); a chat model with "omni" in its id is not it.
        (vec![Text, Image], vec![Video])
    } else if has(&["embed"]) {
        (vec![Text], vec![])
    } else if has(&["tts", "lyria"]) {
        (vec![Text], vec![Audio])
    } else if has(&["transcribe", "whisper"]) {
        (vec![Text, Audio], vec![Text])
    } else if has(&["audio"]) {
        (vec![Text, Audio], vec![Audio])
    } else if has(&["imagen", "image", "banana"]) {
        (vec![Text, Image], vec![Image])
    } else if has(&["veo"]) {
        (vec![Text, Image], vec![Video])
    } else if has(&["robotics", "computer-use", "deep-research", "antigravity", "aqa"]) {
        (vec![Text], vec![])
    } else {
        return None;
    })
}

/// Whether the id says the model is a live voice one (`discovery::roles_from_id`).
pub fn live_by_id(id: &str) -> bool {
    let id = id.to_lowercase();
    ["-live", "native-audio", "realtime"].iter().any(|k| id.contains(k))
}

impl ModelEntry {
    /// The capabilities in force and where the kinds came from (media.md section 1).
    pub fn effective_capabilities(&self) -> (Capabilities, Source, Source) {
        let owner = &self.capabilities;
        let list = self.details.as_ref();
        let rules = rules_by_id(&self.id);
        let text = || vec![Medium::Text];
        let (mut input, from_in) = match (&owner.input, list.filter(|d| !d.inputs.is_empty()), &rules) {
            (Some(i), _, _) => (i.clone(), Source::Owner),
            (None, Some(d), _) => (d.inputs.clone(), Source::List),
            (None, None, Some((i, _))) => (i.clone(), Source::Rules),
            _ => (text(), Source::Rules),
        };
        let (output, from_out) = match (&owner.output, list.filter(|d| !d.outputs.is_empty()), &rules) {
            // A decision model makes none of the four kinds, whatever its id looks like or the dialog says (decision.md section 2).
            _ if self.is_decision() => (Vec::new(), Source::List),
            (Some(o), _, _) => (o.clone(), Source::Owner),
            (None, Some(d), _) => (d.outputs.clone(), Source::List),
            (None, None, Some((_, o))) => (o.clone(), Source::Rules),
            _ => (text(), Source::Rules),
        };
        // A model that reads images (the dialog's "Accepts images" or the list) has `image` among its inputs.
        let reads_images = self.config.supports_image == Some(true) || list.is_some_and(|d| d.image);
        if reads_images && owner.input.is_none() && !input.contains(&Medium::Image) {
            input.push(Medium::Image);
            input.sort();
        }
        let tools = owner.tools.or(self.config.supports_tool_call).or(list.map(|d| d.tools)).unwrap_or(false);
        let reasoning = owner.reasoning.or(list.map(|d| d.reasoning)).unwrap_or(false);
        (Capabilities { input, output, tools, reasoning }, from_in, from_out)
    }

    /// The roles `chat` and `live` that the capabilities give, before the owner's pin: `chat` is text in and text out (and, for a row
    /// of a provider's list, a chat model of that list unless the owner set the outputs); `live` is a live voice model by its id.
    fn derived_core(&self) -> Vec<String> {
        if self.is_decision() {
            return if self.decides() { vec![DECISION.into()] } else { Vec::new() };
        }
        let (caps, _, _) = self.effective_capabilities();
        let owner_output = self.capabilities.output.is_some();
        let listed_chat = owner_output || self.details.as_ref().is_none_or(|d| d.kind == "chat");
        if live_by_id(&self.id) && self.details.as_ref().is_none_or(|d| d.kind == "chat") {
            vec!["live".into()]
        } else if caps.input.contains(&Medium::Text) && caps.output.contains(&Medium::Text) && listed_chat {
            vec!["chat".into()]
        } else {
            Vec::new()
        }
    }

    /// The provider's list says it is a decision model: it writes no text (decision.md section 2). Read from the kind and not from the
    /// roles, so a row whose roles are pinned is one too.
    pub fn is_decision(&self) -> bool {
        self.details.as_ref().is_some_and(|d| d.kind == DECISION)
    }

    /// A decision model KAgent can ask: the job `decisionModel`.
    pub fn decides(&self) -> bool {
        self.details.as_ref().is_some_and(|d| d.decides())
    }

    /// Whether the model may take a text turn: it has the role `chat` and is no decision model (whose pinned roles may still say `chat`).
    pub fn answers_chat(&self) -> bool {
        !self.is_decision() && self.roles.iter().any(|r| r == "chat")
    }

    /// The roles as an error names them: what the model can do, not a pinned role a decision model cannot fill.
    pub fn roles_in_words(&self) -> String {
        if self.is_decision() {
            DECISION.into()
        } else if self.roles.is_empty() {
            "no role".into()
        } else {
            self.roles.join(", ")
        }
    }

    /// Whether the effective outputs hold `image`: the job `imageModel`.
    pub fn makes_images(&self) -> bool {
        self.effective_capabilities().0.output.contains(&Medium::Image)
    }

    /// Whether the effective outputs hold `video`: the job `videoModel` (media.md section 9.4).
    pub fn makes_video(&self) -> bool {
        self.effective_capabilities().0.output.contains(&Medium::Video)
    }

    /// Whether the model makes music: `audio` among the effective outputs and an id that is no speech or live voice one (the job
    /// `musicModel`, media.md section 9.4).
    pub fn makes_music(&self) -> bool {
        let id = self.id.to_lowercase();
        self.effective_capabilities().0.output.contains(&Medium::Audio) && !live_by_id(&id) && !["tts", "transcribe", "whisper"].iter().any(|w| id.contains(w))
    }

    /// The roles the model has now: the pinned `chat` and `live` of the owner, or those derived; then `image` when it makes images.
    pub fn derived_roles(&self) -> Vec<String> {
        let mut roles: Vec<String> = if self.roles_pinned { self.roles.iter().filter(|r| *r != "image").cloned().collect() } else { self.derived_core() };
        if self.makes_images() {
            roles.push("image".into());
        }
        roles
    }

    /// Store the derived roles (after a change of the capabilities, a fetch, a new row).
    pub fn refresh_roles(&mut self) {
        self.roles = self.derived_roles();
    }

    /// The migration and the new rows: where the stored `chat` and `live` differ from the derived ones, the row is pinned as it is,
    /// so no model changes its job. Answers whether it pinned.
    pub fn pin_if_differs(&mut self) -> bool {
        let stored: Vec<String> = self.roles.iter().filter(|r| *r != "image").cloned().collect();
        if !self.roles_pinned && stored != self.derived_core() {
            self.roles_pinned = true;
            self.refresh_roles();
            return true;
        }
        self.refresh_roles();
        false
    }
}

#[cfg(test)]
#[path = "capabilities/tests.rs"]
mod tests;
