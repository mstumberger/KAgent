//! `create_video` (media.md section 9.3): a video from a description, made by the video model as a media job.

use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use kagent_providers::jobs::JobKind;
use serde::Deserialize;
use serde_json::{json, Value};

use super::jobtool::{self, Ask};
use super::MediaCell;

pub struct CreateVideo {
    contract: ToolContract,
    cell: MediaCell,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    prompt: String,
    seconds: Option<u32>,
    aspect: Option<String>,
    from: Option<String>,
}

impl CreateVideo {
    pub fn new(cell: MediaCell) -> Self {
        let contract = ToolContract::read_only(
            "create_video",
            "Make a short video (3 to 15 seconds, 720p, with sound) from a description with the video model the owner set (Settings -> Models -> Model settings). It runs in the background as a media job: the call returns at once with the job's id, the owner sees it on a card, and you are told when it ends; you do not get the video's bytes. It costs money and sends the prompt to the provider, so call it only when the owner asked for a video. `from` is the id of a picture of this conversation to use as a reference image. If the provider refuses the prompt, say so plainly; do not rephrase to get around the refusal.",
            json!({"type":"object","properties":{
                "prompt":{"type":"string","description":"What the video shows, in full sentences (up to 4000 characters)."},
                "seconds":{"type":"integer","minimum":3,"maximum":15,"description":"Length in seconds, 3 to 15 (default 10)."},
                "aspect":{"type":"string","enum":["16:9","9:16"],"description":"16:9 (default, landscape) or 9:16 (portrait)."},
                "from":{"type":"string","description":"The id of a picture to use as a reference image."}
            },"required":["prompt"],"additionalProperties":false}),
        )
        .mutating(SideEffect::Network, Risk::Medium)
        .timeout(150_000, 200_000);
        Self { contract, cell }
    }
}

#[async_trait]
impl Tool for CreateVideo {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        jobtool::assess(&self.contract, self.cell.get().map(Arc::as_ref), input, JobKind::Video)
    }

    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        jobtool::preview(self.cell.get()?, input, JobKind::Video)
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Some(media) = self.cell.get().cloned() else { return Ok(ToolOutput::error("video is not available yet")) };
        let input: Input = match kagent_core::tools::parse(input) {
            Ok(i) => i,
            Err(e) => return Ok(ToolOutput::not_done(&format!("the arguments are wrong ({e})"), "give `prompt`, and optionally `seconds`, `aspect` and `from`")),
        };
        let ask = Ask { prompt: input.prompt, seconds: input.seconds, aspect: input.aspect, instrumental: false, from: input.from };
        Ok(jobtool::run(&media, JobKind::Video, ask, &ctx).await)
    }
}
