//! What the run needs to know about its teacher (training.md section 5): whether it takes tools, whether it is local, and its price.

use kagent_providers::ProviderStore;
use serde::Serialize;

use super::budget::Pricing;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeacherInfo {
    pub model_ref: String,
    pub name: String,
    pub tools: bool,
    /// On this machine or this network (`is_local_url`): the price, the terms line.
    pub local: bool,
    /// On this machine only (`on_this_machine`): whether excerpts of the owner's code may go to it without the owner's confirmation.
    pub on_this_machine: bool,
    #[serde(skip)]
    pub pricing: Pricing,
}

/// The one sentence next to a hosted teacher (training.md section 5, terms). A local teacher gets none.
pub const TERMS: &str = "Some providers' terms forbid training a model on their model's output. Check this provider's terms: it is for you to decide, and KAgent does not block it.";

/// Whether a teacher at `base_url` is on this machine (training.md section 18.3, security work): a loopback address (127.0.0.0/8, `::1`, an
/// IPv4-mapped loopback), `localhost` or `*.localhost`, or a unix socket. A LAN or VPN address and every name that needs a lookup are not:
/// excerpts of the owner's code sent there leave the machine. Stricter on purpose than `is_local_url`, which counts the network too.
pub fn on_this_machine(base_url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url.trim()) else { return false };
    if url.scheme() == "unix" {
        return true;
    }
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()),
        Err(_) => host == "localhost" || host.ends_with(".localhost"),
    }
}

/// The teacher behind a ref `<provider>::<model>` of the owner's providers.
pub fn lookup(providers: &ProviderStore, model_ref: &str) -> Result<TeacherInfo, String> {
    let r = providers.resolve(model_ref).map_err(|e| format!("{e:#}"))?;
    if !r.provider.enabled {
        return Err(format!("the provider {} is switched off", r.provider.name));
    }
    if r.locked() {
        return Err(format!("{} answers only from its own client", r.model.id));
    }
    let local = kagent_providers::local::is_local(&r.provider);
    // KAgent's own router is the daemon's child on this machine whatever address it has at the moment; a router the owner ticked as
    // his own machine at a network address is local for the price, and still not this machine for the owner's code.
    let here = on_this_machine(&r.provider.api.base_url) || r.provider.machine == Some(kagent_providers::config::Machine::Kagent);
    let details = r.model.details.as_ref();
    let price = details.and_then(|d| Some((d.input_price?, d.output_price?)));
    let free = details.is_some_and(|d| d.free);
    let per_million = if free { Some((0.0, 0.0)) } else { price };
    Ok(TeacherInfo { model_ref: model_ref.to_string(), name: format!("{} / {}", r.provider.name, r.model.id), tools: r.config.supports_tool_call, local, on_this_machine: here, pricing: Pricing { local, per_million } })
}

impl TeacherInfo {
    /// The terms line, only for a hosted teacher.
    pub fn terms(&self) -> Option<&'static str> {
        (!self.local).then_some(TERMS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hosted_teacher_has_the_terms_line_and_a_local_one_has_none() {
        let hosted = TeacherInfo { model_ref: "a::b".into(), name: "A / b".into(), tools: true, local: false, on_this_machine: false, pricing: Pricing { local: false, per_million: None } };
        assert!(hosted.terms().unwrap().contains("terms"));
        assert!(TeacherInfo { local: true, ..hosted }.terms().is_none());
    }

    #[test]
    fn only_loopback_and_a_unix_socket_are_on_this_machine_a_lan_or_vpn_address_is_not() {
        for here in ["http://127.0.0.1:11434", "http://127.8.9.10/v1", "http://[::1]:8000", "http://localhost:11434", "http://ollama.localhost", "http://[::ffff:127.0.0.1]:1", "unix:/run/ollama.sock"] {
            assert!(on_this_machine(here), "{here}");
        }
        for away in ["http://192.168.1.20:11434", "http://10.8.0.2:8000", "http://172.16.0.5", "http://[fd00::1]:1", "http://169.254.1.1", "http://[fe80::1]", "http://box.lan:11434", "https://api.example.com", "not a url", "http://0.0.0.0:1"] {
            assert!(!on_this_machine(away), "{away}");
        }
        assert!(kagent_providers::local::is_local_url("http://192.168.1.20:11434"), "the network counts as local for the price and the terms, not for the code");
    }

    #[test]
    fn an_unknown_ref_is_refused_with_the_reason() {
        let dir = std::env::temp_dir().join(format!("kagent-teacher-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = ProviderStore::load(dir.join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
        assert!(lookup(&store, "nope::model").is_err());
        assert!(lookup(&store, "not a ref").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
