//! `create_image` (media.md section 3).

use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::session::artifacts::{ArtifactKind, ArtifactRef, MadeBy};
use kagent_core::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use kagent_providers::images::{Generated, ImageError, ImageMaker, ImageRequest, OpenAiImages, SIZES};
use kagent_providers::price::Quantity;
use kagent_providers::routing::api_base;
use kagent_providers::ApiType;
use serde::Deserialize;
use serde_json::{json, Value};

use super::estimate::{estimate, image_price, Estimate};
use super::{markers, plural, Media, MediaCell};

const MAX_PROMPT_CHARS: usize = 4000;

pub struct CreateImage {
    contract: ToolContract,
    cell: MediaCell,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    pub(super) prompt: String,
    pub(super) size: Option<String>,
    pub(super) n: Option<u64>,
    pub(super) from: Option<String>,
}

impl CreateImage {
    pub fn new(cell: MediaCell) -> Self {
        let contract = ToolContract::read_only(
            "create_image",
            "Make a picture from a description with the image model the owner set (Settings -> Models -> Model settings). The pictures are shown to the owner in the chat as cards with Save; you do not get the pixels back. It costs money on a cloud provider and sends the prompt there, so call it only when the owner asked for a picture. `from` is the id of a picture of this conversation (a made one or one the owner attached) to edit it, for a model that takes images in. If a provider refuses the prompt, say so plainly; do not rephrase to get around the refusal.",
            json!({"type":"object","properties":{
                "prompt":{"type":"string","description":"What the picture shows, in full sentences (up to 4000 characters)."},
                "size":{"type":"string","enum": SIZES,"description":"Width x height; leave out for the provider's default."},
                "n":{"type":"integer","minimum":1,"maximum":4,"description":"How many pictures, 1 to 4 (default 1)."},
                "from":{"type":"string","description":"The id of a picture to edit."}
            },"required":["prompt"],"additionalProperties":false}),
        )
        .mutating(SideEffect::Network, Risk::Medium)
        .timeout(200_000, 300_000);
        Self { contract, cell }
    }
}

/// What the call is about, before it runs: the model, the provider, whether it is local, the price.
pub(super) struct Plan {
    model_ref: String,
    provider: String,
    provider_id: String,
    model: String,
    local: bool,
    price: Option<kagent_providers::price::Price>,
}

/// The plan of a call that uses `model` (a recipe's) or else the `imageModel` setting.
pub(super) fn plan(media: &Media, model: Option<&str>) -> Option<Plan> {
    let model_ref = model.filter(|m| !m.is_empty()).map(str::to_string).unwrap_or_else(|| media.image_model());
    if model_ref.is_empty() {
        return None;
    }
    let r = media.providers.resolve(&model_ref).ok()?;
    let local = kagent_providers::is_local(&r.provider);
    Some(Plan { price: image_price(&r, local, media.providers.templates()), local, provider: r.provider.name.clone(), provider_id: r.provider.id.clone(), model: r.model.id.clone(), model_ref })
}

/// `WxH` of a size the tool takes.
fn pixels_of(size: Option<&str>) -> Option<(u64, u64)> {
    let (w, h) = size?.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// The estimate of `n` pictures of `size` (media.md section 8.1): a size left out is assumed to be 1024x1024 and the estimate says so.
fn estimate_of(plan: &Plan, n: usize, size: Option<&str>) -> Estimate {
    let ((w, h), assumed) = match pixels_of(size) {
        Some(wh) => (wh, None),
        None => ((1024, 1024), Some("assuming 1024x1024".to_string())),
    };
    let q = Quantity { images: n as u64, pixels: Some(n as u64 * w * h), ..Default::default() };
    let note = matches!(plan.price.as_ref().map(|p| p.unit), Some(kagent_providers::price::Unit::Megapixel)).then_some(assumed).flatten();
    estimate(plan.price.as_ref(), plan.local, "create_image", &q, note)
}

fn count_of(input: &Value) -> usize {
    input.get("n").and_then(Value::as_u64).unwrap_or(1).clamp(1, 4) as usize
}

fn prompt_of(input: &Value) -> String {
    input.get("prompt").and_then(Value::as_str).unwrap_or("").trim().to_string()
}

/// The estimate and where it is said: `, estimated 0.08 USD for 2 pictures` / `, price unknown` for a call that costs or may cost.
fn estimate_tail(e: &Estimate, n: usize) -> String {
    match e {
        Estimate::Free => String::new(),
        Estimate::Unknown { .. } => format!(", {}", e.text()),
        Estimate::Priced { .. } => format!(", {} for {}", e.text(), plural(n, "picture")),
    }
}

/// The assessment of a call of `create_image` (or of a recipe that runs it, with its `model`): media.md sections 3 and 8.2.
pub(super) fn assess_call(contract: &ToolContract, media: Option<&Media>, input: &Value, model: Option<&str>) -> CallAssessment {
    let n = count_of(input);
    let Some(plan) = media.and_then(|m| plan(m, model)) else {
        return CallAssessment::from_contract(contract, "make a picture (no image model is set)".into(), "create_image".into());
    };
    let estimate = estimate_of(&plan, n, input.get("size").and_then(Value::as_str));
    let what = prompt_of(input);
    let shown: String = what.chars().take(160).collect();
    let more = if what.chars().count() > 160 { "..." } else { "" };
    let tail = estimate_tail(&estimate, n);
    let mut a = if plan.local {
        CallAssessment::from_contract(contract, format!("make {} with {} ({}), on this machine{tail}: \"{shown}{more}\"", plural(n, "picture"), plan.model, plan.provider), format!("create_image {}", plan.model_ref))
    } else {
        CallAssessment::from_contract(contract, format!("make {} with {} ({}){tail}; the prompt goes to {}: \"{shown}{more}\"", plural(n, "picture"), plan.model, plan.provider, plan.provider), format!("create_image {}", plan.model_ref))
    };
    // A local model costs nothing and sends nothing: no card. A cloud one asks the first time in each conversation.
    if plan.local {
        a.needs_approval = false;
    } else {
        a.ask_first = true;
    }
    a
}

/// The estimate of a call, for the page (`POST /api/media/recipes/:name/render`).
pub(super) fn estimate_input(media: &Media, input: &Value, model: Option<&str>) -> Option<Estimate> {
    Some(estimate_of(&plan(media, model)?, count_of(input), input.get("size").and_then(Value::as_str)))
}

/// The card's text: provider, model, the estimate with what is left of the budget, and the prompt in full.
pub(super) fn preview_call(media: &Media, input: &Value, model: Option<&str>) -> Option<String> {
    let plan = plan(media, model)?;
    let n = count_of(input);
    let e = estimate_of(&plan, n, input.get("size").and_then(Value::as_str));
    let mut lines = format!("Provider: {} ({})\nModel: {}", plan.provider, plan.provider_id, plan.model);
    match &e {
        Estimate::Free => {}
        Estimate::Unknown { why } => lines.push_str(&format!("\nEstimate: price unknown ({why}).")),
        Estimate::Priced { currency, .. } => {
            lines.push_str(&format!("\nEstimate: {} for {}.", e.text(), plural(n, "picture")));
            if let Some(left) = media.budget_left_line(currency) {
                lines.push_str(&format!("\n{left}"));
            }
        }
    }
    lines.push_str(&format!("\nPrompt:\n{}", prompt_of(input)));
    Some(lines)
}

#[async_trait]
impl Tool for CreateImage {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        assess_call(&self.contract, self.cell.get().map(Arc::as_ref), input, None)
    }

    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        preview_call(self.cell.get()?, input, None)
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Some(media) = self.cell.get().cloned() else { return Ok(ToolOutput::error("images are not available yet")) };
        let input: Input = match kagent_core::tools::parse(input) {
            Ok(i) => i,
            Err(e) => return Ok(ToolOutput::not_done(&format!("the arguments are wrong ({e})"), "give `prompt`, and optionally `size`, `n` and `from`")),
        };
        Ok(run(&media, input, &ctx, None).await)
    }
}

fn refusal_next(e: &ImageError) -> &'static str {
    match e {
        ImageError::NoKey | ImageError::WrongKey => "tell the owner to fix the key in Settings -> Models",
        ImageError::Quota => "tell the owner; try later or pick another image model",
        ImageError::Busy(_) | ImageError::Unreachable(_) => "try again in a minute",
        ImageError::Refused(_) => "change the request; do not try to get around the refusal",
        ImageError::Other(_) => "tell the owner what the provider said",
    }
}

/// The call itself. `model` is a recipe's own model (already checked by the recipe); none uses the `imageModel` setting.
pub(super) async fn run(media: &Arc<Media>, input: Input, ctx: &ToolContext, model: Option<&str>) -> ToolOutput {
    let prompt = input.prompt.trim().to_string();
    if prompt.is_empty() || prompt.chars().count() > MAX_PROMPT_CHARS {
        return ToolOutput::not_done("the prompt is empty or over 4000 characters", "write the picture's description in 1 to 4000 characters");
    }
    if let Some(size) = input.size.as_deref().filter(|s| !SIZES.contains(s)) {
        return ToolOutput::not_done(&format!("size {size} is not offered"), &format!("use one of {}, or leave size out", SIZES.join(", ")));
    }
    if input.n.is_some_and(|n| !(1..=4).contains(&n)) {
        return ToolOutput::not_done("n is 1 to 4", "ask for 1 to 4 pictures");
    }
    let n = input.n.unwrap_or(1) as u8;
    let Some(plan) = plan(media, model) else {
        return ToolOutput::not_done("no image model is set", "ask the owner to pick one in Settings -> Models -> Model settings (Image model)");
    };
    let mut r = match media.providers.resolve(&plan.model_ref) {
        Ok(r) if r.provider.enabled && r.model.enabled && r.model.roles.iter().any(|x| x == "image") => r,
        _ => return ToolOutput::not_done(&format!("the image model {} is switched off or no longer makes images", plan.model_ref), "ask the owner to pick another in Settings -> Models -> Model settings"),
    };
    if r.provider.api_key.is_empty() && !plan.local {
        return ToolOutput::not_done(&ImageError::NoKey.plain(&plan.provider), "tell the owner to add the key in Settings -> Models");
    }
    let from = match &input.from {
        None => None,
        Some(id) => {
            if !r.model.effective_capabilities().0.input.contains(&kagent_providers::capabilities::Medium::Image) {
                return ToolOutput::not_done(&format!("{} does not take pictures in, so it cannot edit one", plan.model), "make a new picture, or ask the owner to pick a model that edits");
            }
            match picture_of(media, &ctx.session_id, id).await {
                Some(p) => Some(p),
                None => return ToolOutput::not_done(&format!("no picture {id} in this conversation"), "use the id of a made picture or of one the owner attached"),
            }
        }
    };
    // The budget (media.md section 8.3): checked, and the money held, before anything is sent.
    let estimate = estimate_of(&plan, n as usize, input.size.as_deref());
    let ticket = match media.authorize("create_image", &estimate, &ctx.session_id, &plan.provider_id, &plan.model, &format!("{} ({})", plan.model, plan.provider)).await {
        Ok(t) => t,
        Err(refusal) => return refusal.output(),
    };
    // KAgent's router: its live address and key for this request (local-models.md section 13.5).
    let _flight = match media.providers.reach(&mut r).await {
        Ok(f) => f,
        Err(e) => {
            ticket.release();
            return ToolOutput::not_done(&format!("{e:#}"), "try again, or ask the owner to look at Settings -> Models -> Local models");
        }
    };
    let base = api_base(&r.provider.api, ApiType::OpenaiChatCompletions);
    let maker = OpenAiImages::new(media.http.clone(), &base, &r.provider.api_key);
    let request = ImageRequest { model: plan.model.clone(), prompt: prompt.clone(), n, size: input.size.clone(), from };
    let made = tokio::select! {
        r = maker.make_charged(request) => r,
        () = ctx.cancel.cancelled() => { ticket.release(); return ToolOutput::not_done("the owner stopped the call", "ask what to do instead") }
    };
    let made = match made {
        Ok(m) => m,
        Err(e) => {
            ticket.release();
            return ToolOutput::not_done(&e.plain(&plan.provider), refusal_next(&e));
        }
    };
    // One request, one count, whatever it gave (usage.md).
    media.count(&plan.provider_id, &plan.model);
    let local_base = plan.local.then_some(base.as_str());
    let by = MadeBy { provider: plan.provider_id.clone(), model: plan.model.clone() };
    let (mut kept, mut failed): (Vec<ArtifactRef>, Vec<String>) = (Vec::new(), Vec::new());
    for item in made.items {
        let bytes = match item {
            Generated::Bytes(b) => Ok(b),
            Generated::Url(url) => super::fetch::fetch_picture(&media.transport, &media.http, &url, local_base).await,
        };
        match bytes {
            Ok(b) => match media.sessions.put_artifact(&ctx.session_id, b, by.clone(), Some(prompt.clone()), None).await {
                Ok(a) if a.kind == ArtifactKind::Image => kept.push(a),
                Ok(_) => failed.push("the provider sent something that is not a picture".into()),
                Err(e) => failed.push(e.to_string()),
            },
            Err(why) => failed.push(why),
        }
    }
    // The provider was asked and answered: the money counts, whatever of it could be kept (a stored picture is not what is charged for).
    let spent = ticket.settle(made.charged_usd_micro.map(|m| (m, "USD")));
    let line = markers(&kept);
    let cost = spent.map(|s| format!("\n{s}.")).unwrap_or_default();
    match (kept.len(), failed.first()) {
        (0, Some(why)) => ToolOutput::not_done(&format!("no picture could be kept ({why})"), "try again, or tell the owner"),
        (0, None) => ToolOutput::not_done("the provider gave no picture", "try again, or tell the owner"),
        (k, None) => ToolOutput::ok(format!("made {}, shown to the owner.{cost}\n{line}", plural(k, "image"))),
        (k, Some(why)) => {
            let mut out = ToolOutput::partial(&format!("{} of {n} made and shown to the owner", k), &format!("{} failed ({why})", failed.len()), "tell the owner, or ask again for the rest");
            out.content.push_str(&cost);
            out.content.push('\n');
            out.content.push_str(&line);
            out
        }
    }
}

/// The bytes and type of a picture of the conversation: an artifact, else an image attached to a message.
pub(super) async fn picture_of(media: &Media, session: &str, id: &str) -> Option<(Vec<u8>, String)> {
    if let Ok((bytes, a)) = media.sessions.artifact_file(session, id).await {
        return (a.kind == ArtifactKind::Image).then_some((bytes, a.mime));
    }
    media.sessions.image_file(session, id).await.ok()
}
