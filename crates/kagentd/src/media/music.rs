//! `create_music` (media.md section 9.3): a piece of music from a description, made by the music model as a media job.

use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use kagent_providers::jobs::JobKind;
use serde::Deserialize;
use serde_json::{json, Value};

use super::jobtool::{self, Ask};
use super::MediaCell;

pub struct CreateMusic {
    contract: ToolContract,
    cell: MediaCell,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    prompt: String,
    instrumental: Option<bool>,
}

impl CreateMusic {
    pub fn new(cell: MediaCell) -> Self {
        let contract = ToolContract::read_only(
            "create_music",
            "Make a piece of music from a description with the music model the owner set (Settings -> Models -> Model settings). Length, tempo, key and style go in the prompt. It runs in the background as a media job: the call returns at once with the job's id, the owner sees it on a card, and you are told when it ends; you do not get the audio's bytes. It costs money and sends the prompt to the provider, so call it only when the owner asked for music. Do not name artists or quote lyrics: the provider refuses that. If the provider refuses the prompt, say so plainly; do not rephrase to get around the refusal.",
            json!({"type":"object","properties":{
                "prompt":{"type":"string","description":"What the music sounds like, in full sentences (up to 4000 characters)."},
                "instrumental":{"type":"boolean","description":"true: no vocals."}
            },"required":["prompt"],"additionalProperties":false}),
        )
        .mutating(SideEffect::Network, Risk::Medium)
        .timeout(150_000, 200_000);
        Self { contract, cell }
    }
}

#[async_trait]
impl Tool for CreateMusic {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        jobtool::assess(&self.contract, self.cell.get().map(Arc::as_ref), input, JobKind::Music)
    }

    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        jobtool::preview(self.cell.get()?, input, JobKind::Music)
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Some(media) = self.cell.get().cloned() else { return Ok(ToolOutput::error("music is not available yet")) };
        let input: Input = match kagent_core::tools::parse(input) {
            Ok(i) => i,
            Err(e) => return Ok(ToolOutput::not_done(&format!("the arguments are wrong ({e})"), "give `prompt`, and optionally `instrumental`")),
        };
        let ask = Ask { prompt: input.prompt, seconds: None, aspect: None, instrumental: input.instrumental.unwrap_or(false), from: None };
        Ok(jobtool::run(&media, JobKind::Music, ask, &ctx).await)
    }
}
