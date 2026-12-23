//! The reducer of the adapter in use, behind one type.

use tokio::sync::mpsc;

use kagent_core::model::{ModelDelta, ModelResponse};

use crate::adapters::{anthropic, gemini, ollama, openai_chat, openai_responses};

pub(super) enum Adapter {
    Chat(openai_chat::Reducer),
    Anthropic(anthropic::Reducer),
    Responses(openai_responses::Reducer),
    Ollama(ollama::Reducer),
    Gemini(gemini::Reducer),
}

impl Adapter {
    pub(super) fn feed(&mut self, ev: &crate::sse::SseEvent, deltas: &mpsc::UnboundedSender<ModelDelta>) {
        match self {
            Self::Chat(r) => r.feed(ev, deltas),
            Self::Anthropic(r) => r.feed(ev, deltas),
            Self::Responses(r) => r.feed(ev, deltas),
            Self::Ollama(r) => r.feed(ev, deltas),
            Self::Gemini(r) => r.feed(ev, deltas),
        }
    }
    pub(super) fn finish(self) -> anyhow::Result<ModelResponse> {
        match self {
            Self::Chat(r) => r.finish(),
            Self::Anthropic(r) => Ok(r.finish()),
            Self::Responses(r) => Ok(r.finish()),
            Self::Ollama(r) => r.finish(),
            Self::Gemini(r) => r.finish(),
        }
    }
}
