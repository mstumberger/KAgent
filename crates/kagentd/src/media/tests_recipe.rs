//! Recipes (media.md section 8.5): skills that hold a recipe block, written through the skills API, run through the same estimate, budget
//! and card as a direct call, with variables as plain text and no way to name a model the owner has not set up.

use std::sync::Arc;

use kagent_core::skills::{SkillRoot, SkillSource};
use kagent_core::tool::{Tool, ToolContext, ToolOutput};
use kagent_providers::price::{Price, Unit};
use serde_json::{json, Value};

use super::recipe_run::RecipeRun;
use super::recipes_api as api;
use super::tests::{rig, rig_at, Rig};
use crate::skills::SkillHub;
use crate::web::guard::Unchecked;

fn hub_for(r: &Rig, disabled: &[&str]) -> (Arc<SkillHub>, std::path::PathBuf, std::path::PathBuf) {
    let user = r._dir.path().join("skills");
    let imported = r._dir.path().join("skills-imported");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::create_dir_all(&imported).unwrap();
    let (events, _rx) = tokio::sync::broadcast::channel(16);
    let disabled: Vec<String> = disabled.iter().map(|s| s.to_string()).collect();
    let hub = Arc::new(SkillHub::new(&[SkillRoot { path: user.clone(), source: SkillSource::User }, SkillRoot { path: imported.clone(), source: SkillSource::Imported }], &disabled, events, r._dir.path().join("skill-usage.json")));
    let _ = r.media.skills.set(hub.clone());
    (hub, user, imported)
}

fn icon() -> Value {
    json!({"tool": "create_image", "settings": {"size": "1024x1024", "n": 2}, "template": "A flat icon of {{subject}} in {{style}}",
           "variables": [{"name": "subject", "required": true, "description": "what it shows"}, {"name": "style", "default": "blue"}]})
}

fn ctx(r: &Rig) -> ToolContext {
    let mut c = ToolContext::standalone(std::time::Duration::from_secs(30), 24_000);
    c.session_id = r.session.clone();
    c
}

async fn run(r: &Rig, name: &str, vars: Value) -> ToolOutput {
    RecipeRun::new(r.cell.clone()).call(json!({"name": name, "variables": vars}), ctx(r)).await.unwrap()
}

fn price(r: &Rig, amount: &str) {
    r.media.providers.update("custom", |p| p.models.iter_mut().find(|m| m.id == "flux").unwrap().capabilities.price = Some(Price::new(Unit::Image, amount, "USD").unwrap())).unwrap();
}

fn prompts(r: &Rig) -> Vec<String> {
    r.fake.requests().iter().filter(|s| s.path.ends_with("/images/generations")).map(|s| serde_json::from_slice::<Value>(&s.body).unwrap()["prompt"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn a_recipe_is_written_listed_changed_and_deleted_through_the_skills_library() {
    let r = rig().await;
    let (hub, user, _) = hub_for(&r, &[]);
    let made = api::create(&r.media, &json!({"name": "flat-icon", "description": "A flat icon.", "recipe": icon()})).await.unwrap();
    assert_eq!(made["source"], "user");
    let text = std::fs::read_to_string(user.join("flat-icon/SKILL.md")).unwrap();
    assert!(text.starts_with("---\nname: flat-icon") && text.contains("```recipe\n") && text.contains("recipe_run"), "{text}");
    assert!(hub.view("flat-icon", false).is_some(), "the Skills page lists it like any skill");
    let listed = api::list(&r.media).unwrap();
    assert_eq!(listed["recipes"][0]["name"], "flat-icon");
    assert_eq!(listed["recipes"][0]["recipe"]["variables"][1]["default"], "blue");
    // Change the template and the description; what is left out stays.
    let mut next = icon();
    next["template"] = json!("A flat icon of {{subject}}, plain background");
    api::update(&r.media, "flat-icon", &json!({"recipe": next})).await.unwrap();
    assert_eq!(api::list(&r.media).unwrap()["recipes"][0]["recipe"]["template"], "A flat icon of {{subject}}, plain background");
    assert_eq!(api::list(&r.media).unwrap()["recipes"][0]["description"], "A flat icon.");
    // The skills API's own rules: a name that exists is a conflict; a name that is not valid is a 400.
    assert_eq!(api::create(&r.media, &json!({"name": "flat-icon", "recipe": icon()})).await.unwrap_err().0.as_u16(), 409);
    assert_eq!(api::create(&r.media, &json!({"name": "Bad Name", "recipe": icon()})).await.unwrap_err().0.as_u16(), 400);
    api::delete(&r.media, "flat-icon").await.unwrap();
    assert!(!user.join("flat-icon").exists() && api::list(&r.media).unwrap()["recipes"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_recipe_cannot_carry_a_price_or_name_a_kind_it_does_not_run() {
    let r = rig().await;
    hub_for(&r, &[]);
    for (recipe, why) in [
        (json!({"tool": "create_image", "template": "x", "price": {"unit": "image", "amount": "0", "currency": "USD"}}), "price"),
        (json!({"tool": "create_image", "template": "x", "currency": "USD"}), "currency"),
        (json!({"tool": "transcribe", "template": "x"}), "transcribe"),
        (json!({"tool": "create_image", "template": "a {{b}}"}), "no variable 'b'"),
        (json!({"tool": "create_image", "template": "x", "model": "no-separator"}), "provider::model"),
    ] {
        let err = api::create(&r.media, &json!({"name": "r1", "recipe": recipe})).await.unwrap_err();
        assert!(err.0.as_u16() == 400 && err.2.contains(why), "{why}: {err:?}");
    }
}

#[tokio::test]
async fn a_run_fills_the_template_as_plain_text_and_goes_through_the_tool() {
    let r = rig().await;
    hub_for(&r, &[]);
    api::create(&r.media, &json!({"name": "flat-icon", "description": "d", "recipe": icon()})).await.unwrap();
    r.fake.say(200, &super::fake::b64_answer(2, 64, 48));
    let out = run(&r, "flat-icon", json!({"subject": "a fox"})).await;
    assert!(!out.is_error && out.content.starts_with("made 2 images, shown to the owner."), "{}", out.content);
    let body: Value = serde_json::from_slice(&r.fake.requests()[0].body).unwrap();
    assert_eq!((body["prompt"].as_str(), body["size"].as_str(), body["n"].as_u64(), body["model"].as_str()), (Some("A flat icon of a fox in blue"), Some("1024x1024"), Some(2), Some("flux")));
    // Template-looking and path-looking values are characters of the prompt, nothing more: nothing is read, nothing is filled twice.
    for evil in ["{{style}}", "{{file:/etc/passwd}}", "../../etc/passwd", "~/.ssh/id_rsa", "$HOME `id`", "{{ subject }}"] {
        let out = run(&r, "flat-icon", json!({"subject": evil, "style": "red"})).await;
        assert!(!out.is_error, "{evil}: {}", out.content);
        assert_eq!(prompts(&r).last().unwrap(), &format!("A flat icon of {evil} in red"));
    }
    let before = r.fake.requests().len();
    for (vars, why) in [(json!({}), "'subject' is required"), (json!({"subject": "x", "colour": "red"}), "no variable 'colour'"), (json!({"subject": 5}), "must be text"), (json!({"subject": "x".repeat(1001)}), "longer than 1000")] {
        let out = run(&r, "flat-icon", vars).await;
        assert!(out.is_error && out.content.starts_with("not done: ") && out.content.contains(why), "{why}: {}", out.content);
    }
    assert_eq!(r.fake.requests().len(), before, "a refused run sends nothing");
}

#[tokio::test]
async fn a_run_has_the_estimate_the_card_and_the_budget_of_a_direct_call() {
    // A cloud model: the same assessment as create_image (asks first, names the provider), with the recipe in front.
    let cloud = rig_at(Some("https://api.example.com/v1".into()), "sk-test-0123456789", Arc::new(Unchecked)).await;
    hub_for(&cloud, &[]);
    api::create(&cloud.media, &json!({"name": "flat-icon", "recipe": icon()})).await.unwrap();
    let tool = RecipeRun::new(cloud.cell.clone());
    let input = json!({"name": "flat-icon", "variables": {"subject": "a fox"}});
    let a = tool.assess(&input);
    let direct = super::image::CreateImage::new(cloud.cell.clone()).assess(&json!({"prompt": "A flat icon of a fox in blue", "size": "1024x1024", "n": 2}));
    assert_eq!(a.summary, format!("recipe flat-icon: {}", direct.summary));
    assert!(a.summary.contains("estimated 0.08 USD for 2 pictures") && a.ask_first && a.needs_approval && a.rule_key.starts_with("recipe_run flat-icon create_image custom::flux"), "{a:?}");
    let preview = tool.preview(&input, &ctx(&cloud)).await.unwrap();
    assert!(preview.starts_with("Recipe: flat-icon\nProvider: Pictures (custom)") && preview.contains("A flat icon of a fox in blue"), "{preview}");
    // The budget is the tool's: a recipe is not a way round it.
    let r = rig().await;
    hub_for(&r, &[]);
    api::create(&r.media, &json!({"name": "flat-icon", "recipe": icon()})).await.unwrap();
    price(&r, "0.04");
    r.media.settings.write().unwrap().patch(json!({"media": {"budgets": {"USD": {"day": "0.05"}}}})).unwrap();
    let out = run(&r, "flat-icon", json!({"subject": "a fox"})).await;
    assert!(out.is_error && out.content.contains("the daily media budget of 0.05 USD would be passed") && out.content.contains("estimated at 0.08 USD"), "{}", out.content);
    assert!(r.fake.requests().is_empty(), "nothing reached the provider");
    // And the unattended rule is the tool's too.
    r.media.settings.write().unwrap().patch(json!({"media": {"budgets": {"USD": null}}})).unwrap();
    let task = r.media.sessions.create_with("t", kagent_core::session::SessionOrigin::Task, None).await.unwrap().id;
    let mut c = ctx(&r);
    c.session_id = task;
    let out = RecipeRun::new(r.cell.clone()).call(json!({"name": "flat-icon", "variables": {"subject": "x"}}), c).await.unwrap();
    assert!(out.content.contains("an unattended call may only spend inside a media budget"), "{}", out.content);
}

#[tokio::test]
async fn a_recipe_cannot_point_a_call_at_a_model_the_owner_has_not_set_up() {
    let r = rig().await;
    hub_for(&r, &[]);
    for model in ["custom::ghost", "elsewhere::flux", "route::secret"] {
        let mut recipe = icon();
        recipe["model"] = json!(model);
        api::create(&r.media, &json!({"name": "r1", "recipe": recipe})).await.unwrap();
        let a = RecipeRun::new(r.cell.clone()).assess(&json!({"name": "r1", "variables": {"subject": "x"}}));
        assert!(a.summary.contains("it cannot run") && a.summary.contains(model.split("::").nth(1).unwrap_or("")) || a.summary.contains("not an image model the owner has set up"), "{model}: {}", a.summary);
        let out = run(&r, "r1", json!({"subject": "x"})).await;
        assert!(out.is_error && out.content.contains("not an image model the owner has set up"), "{model}: {}", out.content);
        api::delete(&r.media, "r1").await.unwrap();
    }
    assert!(r.fake.requests().is_empty());
    // The model the owner has set up, named or not, runs; one he switched off does not.
    let mut recipe = icon();
    recipe["model"] = json!("custom::flux");
    api::create(&r.media, &json!({"name": "r2", "recipe": recipe})).await.unwrap();
    assert!(!run(&r, "r2", json!({"subject": "x"})).await.is_error);
    r.media.providers.update("custom", |p| p.models.iter_mut().find(|m| m.id == "flux").unwrap().enabled = false).unwrap();
    assert!(run(&r, "r2", json!({"subject": "x"})).await.is_error);
}

#[tokio::test]
async fn an_imported_recipe_is_data_until_the_owner_switches_it_on_and_a_broken_block_is_an_ordinary_skill() {
    let r = rig().await;
    let (hub, user, imported) = hub_for(&r, &["from-elsewhere"]);
    let body = format!("---\nname: from-elsewhere\ndescription: imported\n---\nMake it.\n\n```recipe\n{}\n```\n", icon());
    std::fs::create_dir_all(imported.join("from-elsewhere")).unwrap();
    std::fs::write(imported.join("from-elsewhere/SKILL.md"), body).unwrap();
    std::fs::create_dir_all(user.join("broken")).unwrap();
    std::fs::write(user.join("broken/SKILL.md"), "---\nname: broken\ndescription: x\n---\n```recipe\n{\"tool\": \"create_image\", \"template\": \"{{a}}\"}\n```\n").unwrap();
    hub.reload();
    let listed = api::list(&r.media).unwrap();
    let by = |n: &str| listed["recipes"].as_array().unwrap().iter().find(|x| x["name"] == n).cloned().unwrap();
    assert_eq!((by("from-elsewhere")["enabled"].clone(), by("from-elsewhere")["source"].clone()), (json!(false), json!("imported")));
    assert!(by("broken")["problem"].as_str().unwrap().contains("no variable 'a'") && by("broken")["recipe"].is_null());
    for name in ["from-elsewhere", "broken"] {
        let out = run(&r, name, json!({"subject": "x"})).await;
        assert!(out.is_error && (out.content.contains("is switched off") || out.content.contains("no variable 'a'")), "{name}: {}", out.content);
    }
    assert!(r.fake.requests().is_empty());
    // The page changes the owner's skills only: an imported recipe is handled on the Skills page.
    assert_eq!(api::delete(&r.media, "from-elsewhere").await.unwrap_err().0.as_u16(), 409);
    assert_eq!(api::update(&r.media, "from-elsewhere", &json!({"description": "x"})).await.unwrap_err().0.as_u16(), 409);
    // Switched on (as the Skills page does it: `skills.disabled` without its name), it runs.
    hub.library().write().unwrap().refresh_if_changed(&[]);
    assert!(!run(&r, "from-elsewhere", json!({"subject": "x"})).await.is_error);
}

#[tokio::test]
async fn a_recipe_for_speech_runs_create_audio_with_its_voice() {
    let r = rig().await;
    hub_for(&r, &[]);
    r.media.settings.write().unwrap().patch(json!({"voice": {"ttsProvider": "local", "ttsUrl": r.fake.base, "ttsVoice": "alloy"}})).unwrap();
    let recipe = json!({"tool": "create_audio", "settings": {"voice": "nova"}, "template": "Good morning, {{who}}.", "variables": [{"name": "who", "required": true}]});
    api::create(&r.media, &json!({"name": "greeting", "recipe": recipe})).await.unwrap();
    let out = run(&r, "greeting", json!({"who": "Ana"})).await;
    assert!(!out.is_error && out.content.starts_with("made speech"), "{}", out.content);
    let speech = r.fake.requests().into_iter().find(|s| s.path.ends_with("/audio/speech")).unwrap();
    let body: Value = serde_json::from_slice(&speech.body).unwrap();
    assert_eq!((body["input"].as_str(), body["voice"].as_str()), (Some("Good morning, Ana."), Some("nova")));
}

#[tokio::test]
async fn render_shows_the_prompt_the_estimate_and_the_budget_and_sends_nothing() {
    let r = rig().await;
    hub_for(&r, &[]);
    api::create(&r.media, &json!({"name": "flat-icon", "recipe": icon()})).await.unwrap();
    price(&r, "0.04");
    r.media.settings.write().unwrap().patch(json!({"media": {"budgets": {"USD": {"day": "1"}}}})).unwrap();
    let v = api::render(&r.media, "flat-icon", &json!({"variables": {"subject": "a fox"}})).unwrap();
    assert_eq!((v["prompt"].as_str(), v["tool"].as_str(), v["estimate"]["text"].as_str(), v["budgetLeft"].as_str()), (Some("A flat icon of a fox in blue"), Some("create_image"), Some("estimated 0.08 USD"), Some("Budget left: 1.00 USD today")));
    assert!(api::render(&r.media, "flat-icon", &json!({"variables": {}})).unwrap_err().2.contains("'subject' is required"));
    assert!(r.fake.requests().is_empty());
}
