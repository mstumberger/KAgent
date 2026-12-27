//! `input` (docs/specs/tools.md section 14): synthetic keyboard and mouse, xdotool on X11 and ydotool on Wayland. A click or a key that
//! would land in KAgent's own window is refused where it is made (time-tracker.md section 13.7.1, `platform::own_window`).

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::platform::own_window::{self, Desk, Landing, RealDesk, Session};
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

pub struct Input {
    contract: ToolContract,
    /// The desktop the input goes to (a fake in tests).
    desk: Arc<dyn Desk>,
    /// The window that has the focus when the call names none (found by `prime`), named in the question.
    pub(super) named: super::named_target::Named,
}

impl Input {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "input",
                "Synthetic keyboard/mouse input (xdotool on X11, ydotool on Wayland): type text, press a key combo (ctrl+s, alt+Tab, Return), click/move the mouse at screen coordinates, scroll. Always give `window` (part of its title) so it is focused right before the input. For chat messages to people use `message` instead. Prefer real tools (open, media, browser, terminal) when they exist.",
                json!({"type":"object","required":["action"],"properties":{
                    "action":{"type":"string","enum":["type","key","click","move","scroll"]},
                    "window":{"type":"string","description":"part of the target window's title (e.g. Signal): it is focused right before the input, so the approval click cannot steal the keys"},
                    "text":{"type":"string","description":"type: text to type"},
                    "enter":{"type":"boolean","description":"type: press Enter after a short pause"},
                    "keys":{"type":"string","description":"key: xdotool key names, e.g. ctrl+s, alt+Tab, Return, ctrl+shift+t"},
                    "x":{"type":"integer"},"y":{"type":"integer"},
                    "button":{"type":"string","enum":["left","middle","right"]},
                    "double":{"type":"boolean"},
                    "amount":{"type":"integer","description":"scroll: lines, negative = up"}
                }}),
            )
            .mutating(SideEffect::System, Risk::Medium),
            desk: Arc::new(RealDesk),
            named: Default::default(),
        }
    }

    /// The tool on another desktop (tests).
    pub fn with_desk(desk: Arc<dyn Desk>) -> Self {
        Self { desk, ..Self::new() }
    }
}

impl Default for Input {
    fn default() -> Self {
        Self::new()
    }
}

/// POSIX ERE escape for `xdotool search --name`.
pub fn regex_escape(s: &str) -> String {
    s.chars().map(|c| if ".^$*+?()[]{}|\\".contains(c) { format!("\\{c}") } else { c.to_string() }).collect()
}

/// xdotool chain prefix that focuses a window by title (synchronously) so the
/// following keys go there, even if an approval click focused KAgent's own window.
pub fn activate_chain(window: &str) -> Vec<String> {
    vec!["search".into(), "--limit".into(), "1".into(), "--name".into(), regex_escape(window.trim()), "windowactivate".into(), "--sync".into()]
}

/// Separate xdotool command that waits, then presses Enter. A pause is needed: apps
/// treat a burst of keys as a paste, and Enter inside a paste is a newline (Claude Code).
pub fn enter_cmd() -> Vec<String> {
    ["xdotool", "sleep", "0.5", "key", "Return"].iter().map(|s| s.to_string()).collect()
}

/// Validated xdotool argv for an input call.
pub fn input_argv(input: &Value) -> Result<Vec<String>, String> {
    let num = |k: &str| input.get(k).and_then(Value::as_i64);
    let mut v = vec!["xdotool".to_string()];
    let window = s(input, "window").trim();
    if !window.is_empty() {
        if window.len() > 120 {
            return Err("window name too long".into());
        }
        v.extend(activate_chain(window));
    }
    match s(input, "action") {
        "type" => {
            let t = s(input, "text");
            if t.is_empty() || t.chars().count() > 2_000 {
                return Err("text required (max 2000 chars)".into());
            }
            // `type` takes every remaining argument as text, so nothing may follow it in
            // the chain: Enter is a separate command (see `enter_cmd`).
            v.extend(["type".into(), "--delay".into(), "8".into(), "--".into(), t.into()]);
        }
        "key" => {
            let k = s(input, "keys").trim();
            let ok = regex::Regex::new(r"^[A-Za-z0-9_]+(\+[A-Za-z0-9_]+)*( [A-Za-z0-9_]+(\+[A-Za-z0-9_]+)*){0,9}$").expect("static");
            if !ok.is_match(k) {
                return Err(format!("bad key combo '{k}'"));
            }
            // The hotkey of KAgent's Talk is the owner's (voice-audio.md section 4, rule 1).
            if let Some(why) = crate::safety::talk::key_refusal(k) {
                return Err(why);
            }
            v.push("key".into());
            v.push("--".into());
            v.extend(k.split(' ').map(String::from));
        }
        "move" | "click" => {
            if let (Some(x), Some(y)) = (num("x"), num("y")) {
                if !(0..=20_000).contains(&x) || !(0..=20_000).contains(&y) {
                    return Err("coordinates out of range".into());
                }
                v.extend(["mousemove".into(), "--sync".into(), x.to_string(), y.to_string()]);
            } else if s(input, "action") == "move" {
                return Err("x and y required".into());
            }
            if s(input, "action") == "click" {
                let b = match s(input, "button") { "middle" => "2", "right" => "3", _ => "1" };
                v.extend(["click".into()]);
                if input.get("double").and_then(Value::as_bool).unwrap_or(false) {
                    v.extend(["--repeat".into(), "2".into()]);
                }
                v.push(b.into());
            }
        }
        "scroll" => {
            let n = num("amount").unwrap_or(3).clamp(-50, 50);
            v.extend(["click".into(), "--repeat".into(), n.abs().max(1).to_string(), if n < 0 { "4" } else { "5" }.into()]);
        }
        a => return Err(format!("unknown action {a}")),
    }
    Ok(v)
}


/// ydotool (Wayland) argv: type, key (input event codes), click, move.
pub fn ydotool_argv(input: &Value) -> Result<Vec<String>, String> {
    let x11 = input_argv(input)?; // same validation
    let mut v = vec!["ydotool".to_string()];
    match s(input, "action") {
        "type" => v.extend(["type".into(), "--".into(), s(input, "text").into()]),
        "key" => {
            v.push("key".into());
            v.extend(crate::platform::desktop::ydotool_key_args(s(input, "keys")).ok_or("unsupported key name for ydotool")?);
        }
        "move" | "click" => {
            if let (Some(x), Some(y)) = (input.get("x").and_then(Value::as_i64), input.get("y").and_then(Value::as_i64)) {
                if s(input, "action") == "move" {
                    v.extend(["mousemove".into(), "--absolute".into(), "-x".into(), x.to_string(), "-y".into(), y.to_string()]);
                    return Ok(v);
                }
                return Err("on Wayland click at coordinates: move first, then click".into());
            }
            let code = match s(input, "button") { "right" => "0xC1", "middle" => "0xC2", _ => "0xC0" };
            v.push("click".into());
            if input.get("double").and_then(Value::as_bool).unwrap_or(false) {
                v.extend(["--repeat".into(), "2".into()]);
            }
            v.push(code.into());
        }
        _ => return Err(format!("{} is not supported on Wayland (validated: {})", s(input, "action"), x11.join(" "))),
    }
    Ok(v)
}

#[async_trait]
impl Tool for Input {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    /// A call that types or presses keys and names no window: which window has the focus now, for the question.
    async fn prime(&self, input: &Value) {
        self.named.clear();
        if !matches!(s(input, "action"), "type" | "key") || !s(input, "window").trim().is_empty() {
            return;
        }
        let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 16_000);
        match crate::platform::active::focused_window(&ctx).await {
            Ok(Some(f)) => self.named.set(input, super::named_target::focused(&f)),
            Ok(None) => self.named.set(input, "no window has the focus".into()),
            Err(_) => self.named.set(input, "the focused window, which this session cannot name".into()),
        }
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let what = match s(input, "action") {
            "type" => format!("type \"{}\"", crate::util::truncate_str(s(input, "text"), 80)),
            "key" => format!("press {}", s(input, "keys")),
            a => format!("mouse {a} {} {}", input.get("x").map(|v| v.to_string()).unwrap_or_default(), input.get("y").map(|v| v.to_string()).unwrap_or_default()),
        };
        let target = s(input, "window").trim();
        let into = if target.is_empty() { self.named.get(input).unwrap_or_else(|| "the focused window".to_string()) } else { format!("'{target}'") };
        let mut a = CallAssessment::from_contract(&self.contract, format!("{what} into {into}"), format!("input {} {target}", s(input, "action")).trim().to_string());
        super::typed::check_input(&mut a, input); // typing an install, a whole-disk search or a destructive command is running it
        a
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        if let Some(why) = super::typed::input_refusal(&input) {
            return Ok(ToolOutput::error(why));
        }
        super::typed::input_sent(&input);
        run(self.desk.as_ref(), &input, &ctx).await
    }
}

/// What an input call does on X11, in order (pure): `before` (activate the named window by its id, move the pointer), then the check of
/// where it lands, then `act` (type, press, click), each an xdotool command without the program's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Steps {
    pub before: Vec<String>,
    pub lands: Lands,
    pub act: Vec<String>,
}

/// Where the input of `act` lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lands {
    /// A move only: nothing lands.
    Nowhere,
    /// Keys: the named window, or the active one.
    Keys,
    /// A click or a scroll: the window under the pointer.
    Pointer,
}

pub fn input_steps(input: &Value, window_id: Option<&str>) -> Result<Steps, String> {
    let mut argv = input_argv(input)?;
    argv.remove(0);
    // `input_argv` begins with the search of the named window: the window was found already, by its id.
    if let Some(at) = argv.iter().position(|w| w == "--sync").filter(|_| argv.first().is_some_and(|w| w == "search")) {
        argv.drain(..=at);
    }
    let mut before: Vec<String> = window_id.map(|id| vec!["windowactivate".into(), "--sync".into(), id.into()]).unwrap_or_default();
    let (lands, act) = match s(input, "action") {
        "type" | "key" => (Lands::Keys, argv),
        "move" => {
            before.extend(argv);
            (Lands::Nowhere, Vec::new())
        }
        _ => {
            let at = argv.iter().position(|w| w == "click").unwrap_or(0);
            let act = argv.split_off(at);
            before.extend(argv);
            (Lands::Pointer, act)
        }
    };
    Ok(Steps { before, lands, act })
}

/// The key combos of a `key` call, in order (validated by `input_argv`).
fn combos(input: &Value) -> Vec<String> {
    s(input, "keys").split_whitespace().map(String::from).collect()
}

fn xdotool(args: &[String]) -> Vec<String> {
    std::iter::once("xdotool".to_string()).chain(args.iter().cloned()).collect()
}

/// An input call on `desk`: a click or a key that would land in KAgent's own window is refused (time-tracker.md section 13.7.1).
pub async fn run(desk: &dyn Desk, input: &Value, ctx: &ToolContext) -> anyhow::Result<ToolOutput> {
    let action = s(input, "action");
    // Typed text may be a command line in a terminal: the shell tool's rules hold for it (time-tracker.md sections 13.2.2 and 13.7.1).
    if action == "type" {
        if let Some(why) = super::terminal::typed_refusal(s(input, "text")) {
            return Ok(ToolOutput::error(why));
        }
    }
    if desk.session() == Session::Wayland {
        if !desk.has("ydotool") {
            return Ok(ToolOutput::error("synthetic input on Wayland needs ydotool + the ydotoold service (access to /dev/uinput)"));
        }
        let argv = match ydotool_argv(input) {
            Ok(a) => a,
            Err(e) => return Ok(ToolOutput::error(e)),
        };
        // Keys go to the active window; a click lands under a pointer that Wayland does not tell.
        let landing = match action {
            "move" => None,
            "type" | "key" => Some(Landing::Active),
            _ => Some(Landing::Unknown),
        };
        if let Some(why) = match landing {
            Some(l) => own_window::check(desk, ctx, l).await,
            None => None,
        } {
            return Ok(ToolOutput::error(why));
        }
        // Keys: one command per combo, each checked against the active window right before it (a combo may switch windows).
        let runs: Vec<Vec<String>> = if action == "key" {
            match combos(input).into_iter().map(|c| ydotool_argv(&serde_json::json!({"action": "key", "keys": c}))).collect::<Result<Vec<_>, _>>() {
                Ok(v) => v,
                Err(e) => return Ok(ToolOutput::error(e)),
            }
        } else {
            vec![argv]
        };
        for (i, one) in runs.iter().enumerate() {
            if i > 0 {
                if let Some(why) = own_window::check(desk, ctx, Landing::Active).await {
                    return Ok(ToolOutput::error(why));
                }
            }
            let r = desk.run(ctx, one).await?;
            if !r.success() {
                return Ok(ToolOutput::error(format!("{} (is ydotoold running?)", r.render())));
            }
        }
        return Ok(ToolOutput::ok(format!("{action} done")));
    }
    if !desk.has("xdotool") {
        return Ok(ToolOutput::error(format!("xdotool is not installed; the owner can run: {}", crate::platform::install_cmd("xdotool"))));
    }
    if let Err(e) = input_argv(input) {
        return Ok(ToolOutput::error(e));
    }
    let window = s(input, "window").trim();
    let id = if window.is_empty() {
        None
    } else {
        match desk.search(ctx, &["--name".into(), regex_escape(window)], false).await {
            Ok(Some(id)) => Some(id),
            Ok(None) => return Ok(ToolOutput::error(format!("no window titled like '{window}' (windows list shows titles)"))),
            Err(e) => return Ok(ToolOutput::error(e)),
        }
    };
    let steps = match input_steps(input, id.as_deref()) {
        Ok(st) => st,
        Err(e) => return Ok(ToolOutput::error(e)),
    };
    // Keys: the named window is checked before it is activated, and the active window after (an activation that did not happen).
    if steps.lands == Lands::Keys {
        if let Some(why) = own_window::check(desk, ctx, id.clone().map(Landing::Window).unwrap_or(Landing::Active)).await {
            return Ok(ToolOutput::error(why));
        }
    }
    if !steps.before.is_empty() {
        let r = desk.run(ctx, &xdotool(&steps.before)).await?;
        if !r.success() {
            return Ok(ToolOutput::error(r.render()));
        }
    }
    let after = match steps.lands {
        Lands::Nowhere => None,
        Lands::Keys => own_window::check(desk, ctx, Landing::Active).await,
        Lands::Pointer => own_window::check(desk, ctx, Landing::Pointer).await,
    };
    if let Some(why) = after {
        return Ok(ToolOutput::error(why));
    }
    let mut r = None;
    if action == "key" {
        // One command per combo, each checked right before it: `alt+Tab Return` must not switch to KAgent's window and press there.
        for (i, combo) in combos(input).into_iter().enumerate() {
            if i > 0 {
                if let Some(why) = own_window::check(desk, ctx, Landing::Active).await {
                    return Ok(ToolOutput::error(why));
                }
            }
            let one = desk.run(ctx, &xdotool(&["key".into(), "--".into(), combo])).await?;
            let failed = !one.success();
            r = Some(one);
            if failed {
                break;
            }
        }
    } else if !steps.act.is_empty() {
        // `type`: the text is one command; text alone cannot switch windows (xdotool types characters, never a modifier combo).
        r = Some(desk.run(ctx, &xdotool(&steps.act)).await?);
    }
    if r.as_ref().is_none_or(|r| r.success()) && action == "type" && input.get("enter").and_then(Value::as_bool).unwrap_or(false) {
        if let Some(why) = own_window::check(desk, ctx, Landing::Active).await {
            return Ok(ToolOutput::error(why));
        }
        r = Some(desk.run(ctx, &enter_cmd()).await?);
    }
    Ok(match r {
        Some(r) if !r.success() => ToolOutput::error(r.render()),
        _ => ToolOutput::ok(format!("{action} done")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_validation() {
        assert_eq!(input_argv(&json!({"action":"key","keys":"ctrl+s"})).unwrap(), vec!["xdotool", "key", "--", "ctrl+s"]);
        assert_eq!(
            input_argv(&json!({"action":"type","text":"hi","window":"Signal (2)","enter":true})).unwrap(),
            vec!["xdotool", "search", "--limit", "1", "--name", "Signal \\(2\\)", "windowactivate", "--sync", "type", "--delay", "8", "--", "hi"]
        );
        assert!(input_argv(&json!({"action":"key","keys":"ctrl+s; rm -rf"})).is_err());
        assert_eq!(input_argv(&json!({"action":"type","text":"-n hi"})).unwrap().last().unwrap(), "-n hi");
        assert_eq!(input_argv(&json!({"action":"click","x":10,"y":20,"button":"right"})).unwrap(), vec!["xdotool", "mousemove", "--sync", "10", "20", "click", "3"]);
        assert_eq!(input_argv(&json!({"action":"scroll","amount":-2})).unwrap(), vec!["xdotool", "click", "--repeat", "2", "4"]);
        assert!(input_argv(&json!({"action":"move"})).is_err());
        assert_eq!(ydotool_argv(&json!({"action":"key","keys":"ctrl+s"})).unwrap(), vec!["ydotool", "key", "29:1", "31:1", "31:0", "29:0"]);
        assert_eq!(ydotool_argv(&json!({"action":"type","text":"-hi"})).unwrap(), vec!["ydotool", "type", "--", "-hi"]);
        assert_eq!(ydotool_argv(&json!({"action":"click","button":"right"})).unwrap(), vec!["ydotool", "click", "0xC1"]);
        assert!(ydotool_argv(&json!({"action":"scroll"})).is_err());
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod input_tests;
