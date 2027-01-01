//! `GET /api/resources`: what is held now (resources.md section 2).

use std::collections::HashSet;

use kagent_providers::config::{ApiType, Machine as OwnMachine, ProviderEntry};
use kagent_providers::local::is_this_machine;

use super::machine::Process;
use super::{router, GpuUse, Held, MemoryUse, Others, Reading, Sources, Target};
use crate::local_models::ollama;
use crate::local_models::runtime::detect;

/// What the processes of one reading are.
struct Seen {
    procs: Vec<Process>,
    apps: Option<Vec<(u32, u64)>>,
    turns: Vec<String>,
}

/// The arguments' value after `name`.
fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].as_str())
}

/// The address and key of a provider that may be the owner's own router: enabled, chat completions, a loopback literal, and not
/// KAgent's router.
pub(super) fn owner_address(p: &ProviderEntry) -> Option<(String, String)> {
    let usable = p.enabled && p.machine != Some(OwnMachine::Kagent) && p.api.api_type == ApiType::OpenaiChatCompletions && kagent_providers::server_facts::is_readable(&p.api.base_url);
    usable.then(|| (kagent_providers::router::root_of(&p.api.base_url), p.api_key.clone()))
}

/// The model process of a router: its child started with `--alias <id>`.
fn child_of(procs: &[Process], router: u32, model: &str) -> Option<u32> {
    procs.iter().find(|p| p.ppid == router && arg(&p.args, "--alias") == Some(model)).map(|p| p.pid)
}

fn under(procs: &[Process], mut pid: u32, top: u32) -> bool {
    for _ in 0..64 {
        let Some(p) = procs.iter().find(|p| p.pid == pid) else { return false };
        if p.ppid == top {
            return true;
        }
        pid = p.ppid;
    }
    false
}

/// A turn uses `provider::model` (a named credential of the provider counts too).
fn in_turn(turns: &[String], provider: &str, model: &str) -> bool {
    turns.iter().any(|t| t.split_once("::").is_some_and(|(p, m)| p.split('#').next() == Some(provider) && m == model))
}

impl Sources {
    fn numbers(&self, held: &mut Held, pid: Option<u32>, seen: &Seen) {
        held.pid = pid;
        let Some(pid) = pid else { return };
        (held.ram_mb, held.swap_mb) = self.machine.memory_of(pid);
        held.gpu_mb = seen.apps.as_ref().map(|a| a.iter().filter(|(p, _)| *p == pid).map(|(_, mb)| mb).sum());
    }

    /// The providers that are this model's server, by address.
    fn busy_of(&self, providers: &[String], model: &str, turns: &[String]) -> Option<String> {
        if providers.iter().any(|p| self.providers.in_flight.of(p, model) > 0) {
            return Some("a request is in flight".into());
        }
        providers.iter().any(|p| in_turn(turns, p, model)).then(|| "a turn is using it".to_string())
    }

    fn entry(&self, kind: &'static str, id: String, name: &str, state: &str, busy: Option<String>, target: Target) -> Held {
        let busy = busy.or_else(|| (state == "loading").then(|| "it is loading".to_string()));
        Held { id, kind, name: name.to_string(), state: state.to_string(), busy: busy.is_some(), why: busy, freeable: true, target, ..Default::default() }
    }

    async fn own_router(&self, seen: &Seen, out: &mut Vec<Held>) {
        let lm = &self.local_models;
        let Some(pid) = lm.router_pid() else { return };
        let own: Vec<String> = self.providers.providers().providers.values().filter(|p| p.machine == Some(OwnMachine::Kagent)).map(|p| p.id.clone()).collect();
        for m in lm.router_held().await {
            // A sleeping model is not busy: only a request to it would be.
            let sleeping = m.status == "sleeping";
            let busy = self.busy_of(&own, &m.id, if sleeping { &[] } else { &seen.turns })
                .or_else(|| (!sleeping && lm.router_in_flight()).then(|| "KAgent's router has a request under way".to_string()))
                .or_else(|| lm.measuring_now().then(|| "a measurement is running".to_string()));
            let mut held = self.entry("ownRouter", format!("own:{}", m.id), &m.id, &m.status, busy, Target::Own(m.id.clone()));
            self.numbers(&mut held, child_of(&seen.procs, pid, &m.id), seen);
            out.push(held);
        }
    }

    /// The owner's own routers: enabled providers at a loopback literal whose server says it is a router.
    async fn owner_routers(&self, seen: &Seen, out: &mut Vec<Held>) {
        let file = self.providers.providers();
        let mut roots: Vec<(String, String, Vec<String>)> = Vec::new();
        for p in file.providers.values() {
            let Some((root, key)) = owner_address(p) else { continue };
            match roots.iter_mut().find(|(r, ..)| *r == root) {
                Some((_, _, ids)) => ids.push(p.id.clone()),
                None => roots.push((root, key, vec![p.id.clone()])),
            }
        }
        roots.sort();
        let listeners = detect::foreign_servers(&self.machine.proc_root, &self.local_models.presets_file());
        for (root, key, ids) in roots {
            if !router::is_router_server(&root, &key).await {
                continue;
            }
            let port = reqwest::Url::parse(&root).ok().and_then(|u| u.port_or_known_default());
            let server = listeners.iter().find(|f| port.is_some_and(|p| f.ports.contains(&p))).map(|f| f.pid);
            for (model, state) in router::held_models(&root, &key).await {
                let target = Target::Router { base: root.clone(), key: key.clone(), model: model.clone() };
                let mut held = self.entry("router", format!("router:{}:{model}", port.unwrap_or(0)), &model, &state, self.busy_of(&ids, &model, if state == "sleeping" { &[] } else { &seen.turns }), target);
                self.numbers(&mut held, server.and_then(|s| child_of(&seen.procs, s, &model)), seen);
                out.push(held);
            }
        }
    }

    /// The local Ollama models KAgent asked for (the keeper's list) that Ollama has in memory; its own numbers, swap is not said.
    async fn ollama_models(&self, seen: &Seen, out: &mut Vec<Held>) {
        let (tracked, _) = self.keeper.snapshot();
        let tracked: Vec<_> = tracked.into_iter().filter(|t| is_this_machine(&t.base)).collect();
        let bases: HashSet<String> = tracked.iter().map(|t| t.base.clone()).collect();
        let local: Vec<String> = self.providers.providers().providers.values().filter(|p| is_this_machine(&p.api.base_url)).map(|p| p.id.clone()).collect();
        let pulls = self.local_models.pull_rows();
        for base in bases {
            let Some(loaded) = ollama::loaded_memory(&base).await else { continue };
            for (name, total, vram) in loaded {
                let Some(t) = tracked.iter().find(|t| t.base == base && (ollama::same_id(&t.model, &name) || ollama::same_id(&name, &t.model))) else { continue };
                let busy = (t.in_flight > 0).then(|| "a request is in flight".to_string())
                    .or_else(|| self.busy_of(&local, &t.model, &seen.turns))
                    .or_else(|| pulls.iter().any(|r| ollama::same_id(&r.id, &name) && r.state == crate::local_models::PullState::Pulling).then(|| "it is being downloaded".to_string()))
                    .or_else(|| self.local_models.measuring_now().then(|| "a measurement is running".to_string()));
                let mut held = self.entry("ollama", format!("ollama:{name}"), &name, "loaded", busy, Target::Ollama { base: base.clone(), name: name.clone() });
                held.gpu_mb = vram;
                held.ram_mb = total.zip(vram).map(|(t, v)| t.saturating_sub(v));
                out.push(held);
            }
        }
    }

    /// Programs KAgent runs now that hold graphics memory, and the daemon itself. Neither is freed.
    fn own_processes(&self, seen: &Seen, out: &mut Vec<Held>) {
        let me = std::process::id();
        let router = self.local_models.router_pid();
        for (pid, _) in seen.apps.iter().flatten() {
            let listed = out.iter().any(|h| h.pid == Some(*pid)) || router.is_some_and(|r| *pid == r || under(&seen.procs, *pid, r));
            if listed || !under(&seen.procs, *pid, me) {
                continue;
            }
            let name = self.machine.name_of(*pid).unwrap_or_else(|| format!("process {pid}"));
            let mut held = self.entry("helper", format!("helper:{pid}"), &name, "running", Some("a program KAgent runs now; it ends by itself".into()), Target::Nothing);
            held.freeable = false;
            self.numbers(&mut held, Some(*pid), seen);
            out.push(held);
        }
        let mut daemon = self.entry("daemon", "daemon".into(), "KAgent's daemon", "running", None, Target::Nothing);
        (daemon.freeable, daemon.why) = (false, Some("the daemon itself".into()));
        self.numbers(&mut daemon, Some(me), seen);
        out.push(daemon);
    }

    pub async fn read(&self) -> Reading {
        let seen = Seen { procs: self.machine.processes(), apps: self.machine.gpu_apps().await, turns: self.agent.models_in_turns() };
        let mut held = Vec::new();
        self.own_router(&seen, &mut held).await;
        self.owner_routers(&seen, &mut held).await;
        self.ollama_models(&seen, &mut held).await;
        self.own_processes(&seen, &mut held);
        let gpus: Vec<GpuUse> = self.machine.gpus().await.into_iter().enumerate().map(|(index, g)| GpuUse { index, used_mb: g.vram_total_mb.saturating_sub(g.vram_free_mb), total_mb: g.vram_total_mb, name: g.name }).collect();
        let (available_mb, swap_used_mb, swap_total_mb) = self.machine.meminfo();
        let others = Others {
            gpu_mb: (!gpus.is_empty()).then(|| gpus.iter().map(|g| g.used_mb).sum::<u64>().saturating_sub(held.iter().filter_map(|h| h.gpu_mb).sum())),
            swap_mb: swap_used_mb.map(|used| used.saturating_sub(held.iter().filter_map(|h| h.swap_mb).sum())),
        };
        Reading { gpus, memory: MemoryUse { available_mb, swap_used_mb, swap_total_mb }, held, others }
    }
}
