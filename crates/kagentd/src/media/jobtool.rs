//! What `create_video` and `create_music` share (media.md section 9.3): the model of the job, its price and estimate, the assessment and
//! the card, the start through the job store and the result with its job marker.

use std::sync::Arc;

use kagent_core::tool::{CallAssessment, ToolContext, ToolContract, ToolOutput};
use kagent_providers::capabilities::Medium;
use kagent_providers::jobs::JobKind;
use kagent_providers::price::{money, Price, Quantity};
use kagent_providers::is_local_url;
use serde_json::Value;

use super::estimate::{estimate, media_price, Estimate};
use super::jobs::JobStart;
use super::{plural, Media};

pub const MAX_PROMPT_CHARS: usize = 4000;
/// The note on the card: a job outlives the tool call and a restart.
const BACKGROUND_NOTE: &str = "It runs in the background; a restart of KAgent does not lose it.";

/// The model a job uses and what it costs.
pub struct JobPlan {
    pub model_ref: String,
    pub provider: String,
    pub provider_id: String,
    pub model: String,
    pub local: bool,
    pub price: Option<Price>,
}

pub fn tool_of(kind: JobKind) -> &'static str {
    match kind {
        JobKind::Video => "create_video",
        JobKind::Music => "create_music",
    }
}

fn setting_of(kind: JobKind) -> (&'static str, &'static str) {
    match kind {
        JobKind::Video => ("video", "Video model"),
        JobKind::Music => ("music", "Music model"),
    }
}

/// The plan of a job of `kind` with the model its setting names.
pub fn plan(media: &Media, kind: JobKind) -> Option<JobPlan> {
    let model_ref = match kind {
        JobKind::Video => media.video_model(),
        JobKind::Music => media.music_model(),
    };
    if model_ref.is_empty() {
        return None;
    }
    let r = media.providers.resolve(&model_ref).ok()?;
    let local = is_local_url(&r.provider.api.base_url);
    Some(JobPlan { price: media_price(&r, local, media.providers.templates()), local, provider: r.provider.name.clone(), provider_id: r.provider.id.clone(), model: r.model.id.clone(), model_ref })
}

/// The length of a video call: `seconds` (3 to 15, default 10) and `aspect` (`16:9` or `9:16`).
pub fn seconds_of(input: &Value) -> u32 {
    input.get("seconds").and_then(Value::as_u64).unwrap_or(10).clamp(3, 15) as u32
}

pub fn aspect_of(input: &Value) -> String {
    input.get("aspect").and_then(Value::as_str).filter(|a| matches!(*a, "16:9" | "9:16")).unwrap_or("16:9").to_string()
}

pub fn estimate_of(plan: &JobPlan, kind: JobKind, input: &Value) -> Estimate {
    let q = match kind {
        JobKind::Video => Quantity { millis: Some(u64::from(seconds_of(input)) * 1000), ..Default::default() },
        // A song has no length KAgent knows: a per-second price is unknown for it.
        JobKind::Music => Quantity::default(),
    };
    estimate(plan.price.as_ref(), plan.local, tool_of(kind), &q, None)
}

/// ` for 10 seconds` / ` for 1 song`: what a priced estimate is for.
fn for_what(kind: JobKind, input: &Value) -> String {
    match kind {
        JobKind::Video => format!(" for {}", plural(seconds_of(input) as usize, "second")),
        JobKind::Music => " for 1 song".to_string(),
    }
}

/// ` for an estimated 0.70 USD` / ` for an unknown price` / nothing when it is free: said before the first comma of the summary, so
/// live voice, which reads the summary up to a clause, always says it (review 2, SH3).
fn price_words(e: &Estimate) -> String {
    match e {
        Estimate::Free => String::new(),
        Estimate::Unknown { .. } => " for an unknown price".into(),
        Estimate::Priced { micro, currency, note } => format!(" for an estimated {}{}", money(*micro, currency), note.as_ref().map(|n| format!(" ({n})")).unwrap_or_default()),
    }
}

/// `make a 10 s video` / `make a piece of music`.
fn short(kind: JobKind, input: &Value) -> String {
    match kind {
        JobKind::Video => format!("make a {} s video", seconds_of(input)),
        JobKind::Music => "make a piece of music".to_string(),
    }
}

/// `, 16:9, 720p` for a video: the rest of what is made.
fn shape(kind: JobKind, input: &Value) -> String {
    match kind {
        JobKind::Video => format!(", {}, 720p", aspect_of(input)),
        JobKind::Music => String::new(),
    }
}

fn what(kind: JobKind, input: &Value) -> String {
    match kind {
        JobKind::Video => format!("make a {} s video ({}, 720p)", seconds_of(input), aspect_of(input)),
        JobKind::Music => "make a piece of music".to_string(),
    }
}

fn prompt_of(input: &Value) -> String {
    input.get("prompt").and_then(Value::as_str).unwrap_or("").trim().to_string()
}

/// The assessment (media.md section 9.3): a cloud job ASKS EVERY TIME, in every mode, full control included, with its price on the card;
/// no remembered Always, no "this conversation" and no tool override Allow answers it (review 1, M3: unlike `create_image`, a job costs up
/// to a dollar a call and a loop would otherwise be bounded only by the caps).
pub fn assess(contract: &ToolContract, media: Option<&Media>, input: &Value, kind: JobKind) -> CallAssessment {
    let tool = tool_of(kind);
    let Some(plan) = media.and_then(|m| plan(m, kind)) else {
        return CallAssessment::from_contract(contract, format!("{} (no {} model is set)", what(kind, input), setting_of(kind).0), tool.into());
    };
    let e = estimate_of(&plan, kind, input);
    let prompt = prompt_of(input);
    let shown: String = prompt.chars().take(160).collect();
    let more = if prompt.chars().count() > 160 { "..." } else { "" };
    let (short, price, shape) = (short(kind, input), price_words(&e), shape(kind, input));
    let summary = if plan.local {
        format!("{short}{price} with {} ({}), on this machine{shape}: \"{shown}{more}\"", plan.model, plan.provider)
    } else {
        format!("{short}{price} with {} ({}){shape}; the prompt goes to {}: \"{shown}{more}\"", plan.model, plan.provider, plan.provider)
    };
    // The length is in the key too, so no rule could ever stretch a short approval to a long job.
    let key = match kind {
        JobKind::Video => format!("{tool} {} {}s {}", plan.model_ref, seconds_of(input), aspect_of(input)),
        JobKind::Music => format!("{tool} {}", plan.model_ref),
    };
    let mut a = CallAssessment::from_contract(contract, summary, key);
    if plan.local {
        a.needs_approval = false;
    } else {
        a.needs_approval = true;
        a.always_ask = true;
        a.full_asks = true;
        // Nobody answers a card in a task, a workflow, a subagent or an outside agent: refused there before any card (review 2, SH4).
        // Telegram is the owner writing: it is asked there as anywhere.
        a.attended_only = true;
        a.ask_reason = Some("a paid media job asks the owner every time, with its price; this version runs none unattended".into());
    }
    a
}

/// The card: provider, model, the length, the estimate with what is left of the budget, the note and the prompt in full.
pub fn preview(media: &Media, input: &Value, kind: JobKind) -> Option<String> {
    let plan = plan(media, kind)?;
    let e = estimate_of(&plan, kind, input);
    let mut lines = format!("Provider: {} ({})\nModel: {}", plan.provider, plan.provider_id, plan.model);
    match kind {
        JobKind::Video => lines.push_str(&format!("\nLength: {} s, {}, 720p", seconds_of(input), aspect_of(input))),
        JobKind::Music if input.get("instrumental").and_then(Value::as_bool) == Some(true) => lines.push_str("\nInstrumental only, no vocals."),
        JobKind::Music => {}
    }
    match &e {
        Estimate::Free => {}
        Estimate::Unknown { why } => lines.push_str(&format!("\nEstimate: price unknown ({why}).")),
        Estimate::Priced { currency, .. } => {
            lines.push_str(&format!("\nEstimate: {}{}.", e.text(), for_what(kind, input)));
            if let Some(left) = media.budget_left_line(currency) {
                lines.push_str(&format!("\n{left}"));
            }
        }
    }
    lines.push_str(&format!("\n{BACKGROUND_NOTE}\nPrompt:\n{}", prompt_of(input)));
    Some(lines)
}

/// What a tool asks for, checked.
pub struct Ask {
    pub prompt: String,
    pub seconds: Option<u32>,
    pub aspect: Option<String>,
    pub instrumental: bool,
    pub from: Option<String>,
}

/// The call: the checks, then the job store opens, pays for and submits the job.
pub async fn run(media: &Arc<Media>, kind: JobKind, ask: Ask, ctx: &ToolContext) -> ToolOutput {
    let tool = tool_of(kind);
    let (word, setting) = setting_of(kind);
    let prompt = ask.prompt.trim().to_string();
    if prompt.is_empty() || prompt.chars().count() > MAX_PROMPT_CHARS {
        return ToolOutput::not_done("the prompt is empty or over 4000 characters", &format!("describe the {word} in 1 to 4000 characters"));
    }
    if ask.seconds.is_some_and(|s| !(3..=15).contains(&s)) {
        return ToolOutput::not_done("seconds is 3 to 15", "ask for 3 to 15 seconds, or leave it out for 10");
    }
    if let Some(a) = ask.aspect.as_deref().filter(|a| !matches!(*a, "16:9" | "9:16")) {
        return ToolOutput::not_done(&format!("aspect {a} is not offered"), "use 16:9 or 9:16, or leave it out");
    }
    let Some(plan) = plan(media, kind) else {
        return ToolOutput::not_done(&format!("no {word} model is set"), &format!("ask the owner to pick one in Settings -> Models -> Model settings ({setting})"));
    };
    let r = match media.providers.resolve(&plan.model_ref) {
        Ok(r) if r.provider.enabled && r.model.enabled && if kind == JobKind::Video { r.model.makes_video() } else { r.model.makes_music() } => r,
        _ => return ToolOutput::not_done(&format!("the {word} model {} is switched off or no longer makes {word}", plan.model_ref), "ask the owner to pick another in Settings -> Models -> Model settings"),
    };
    if r.provider.api_key.is_empty() && !plan.local {
        return ToolOutput::not_done(&format!("{} needs an API key", plan.provider), "tell the owner to add the key in Settings -> Models");
    }
    let image = match &ask.from {
        None => None,
        Some(id) => {
            if !r.model.effective_capabilities().0.input.contains(&Medium::Image) {
                return ToolOutput::not_done(&format!("{} does not take pictures in", plan.model), "leave `from` out, or ask the owner to pick a model that does");
            }
            match super::image::picture_of(media, &ctx.session_id, id).await {
                Some(p) => Some(p),
                None => return ToolOutput::not_done(&format!("no picture {id} in this conversation"), "use the id of a made picture or of one the owner attached"),
            }
        }
    };
    let input = serde_json::json!({"seconds": ask.seconds, "aspect": ask.aspect});
    let estimate = estimate_of(&plan, kind, &input);
    let start = JobStart {
        session: ctx.session_id.clone(),
        kind,
        provider_id: plan.provider_id.clone(),
        model: plan.model.clone(),
        prompt,
        seconds: (kind == JobKind::Video).then(|| seconds_of(&input)),
        aspect: (kind == JobKind::Video).then(|| aspect_of(&input)),
        instrumental: ask.instrumental,
        image,
        estimate,
        who: format!("{} ({})", plan.model, plan.provider),
    };
    let row = match media.start_job(start, tool).await {
        Ok(row) => row,
        Err(out) => return out,
    };
    let view = super::jobs::view(&row);
    let cost = view["estimate"].as_str().filter(|e| e.starts_with("estimated")).map(|e| format!("\n{e}.")).unwrap_or_default();
    let marker = format!("::job{{id=\"{}\" kind=\"{word}\"}}", row.id);
    let length = if kind == JobKind::Video { format!(" ({} s, {})", seconds_of(&input), aspect_of(&input)) } else { String::new() };
    match row.state.as_str() {
        "done" => {
            let artifact = match &row.artifact {
                Some(id) => media.sessions.artifact_ref(&row.session, id).await.ok().map(|a| format!("\n{}", a.marker())).unwrap_or_default(),
                None => String::new(),
            };
            ToolOutput::ok(format!("made the {word}{length}, shown to the owner.{cost}\n{marker}{artifact}"))
        }
        "running" | "downloading" | "submitting" => {
            let held = if row.sync { " It is held as one call: a restart of KAgent loses it, and it counts as spent." } else { "" };
            ToolOutput::ok(format!("started {word} job {}{length}; it runs in the background and the owner sees it on its card. You are told when it ends.{held}{cost}\n{marker}", row.id))
        }
        state => ToolOutput::not_done(&format!("the {word} job ended {} ({})", state.replace('_', " "), super::jobs::provider_words(row.error.as_deref().unwrap_or("no reason given"))), "tell the owner"),
    }
}
