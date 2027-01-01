//! Whether a provider is on this machine or this network, and whether a model is free (chooser.md section 2).

/// "Local" means the model's provider is on this machine or this network: the address of its base URL is a
/// loopback, private (10/8, 172.16/12, 192.168/16, fc00::/7) or link-local IP literal, or the name
/// `localhost`. A host name that needs a lookup (`box.lan`, `ollama.com`) is not decided here and counts as NOT local:
/// a frame is never sent to a name nobody checked. The API type does not decide: Ollama can run on a server
/// the owner does not own. This one function is the whole rule.
pub fn is_local_url(base_url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url.trim()) else { return false };
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80,
        Err(_) => host == "localhost" || host.ends_with(".localhost"),
    }
}

/// The template of a llama.cpp router, KAgent's own and one at another address (local-models.md section 13).
pub const ROUTER_TEMPLATE: &str = "llama-router";

/// A provider that is a llama.cpp router: it gets the router's client behaviour (`crate::router`).
pub fn is_router(p: &crate::ProviderEntry) -> bool {
    p.template_id == ROUTER_TEMPLATE || p.machine == Some(crate::config::Machine::Kagent)
}

/// Whether a provider is local, the one rule for pricing and the local-only features (chooser.md section 2). A router is local when it
/// is KAgent's own, when the owner ticked "This is my own machine" on it, or when its address is this machine (loopback, `localhost`);
/// a router at a private address without the tick is not (a network is not the owner's machine by itself). Any other provider: by its
/// address, `is_local_url`.
pub fn is_local(p: &crate::ProviderEntry) -> bool {
    if p.machine.is_some() {
        return true;
    }
    if is_router(p) {
        return is_this_machine(&p.api.base_url);
    }
    is_local_url(&p.api.base_url)
}

/// Whether a request to this provider follows no redirect: one that counts as local, or whose address is on this machine or network. Such a
/// server must not be able to send a prompt on to another host.
pub fn follows_no_redirect(p: &crate::ProviderEntry) -> bool {
    is_local(p) || is_local_url(&p.api.base_url)
}

/// A loopback IP literal or the name `localhost`: the one rule for "only this machine" (the server facts read, `is_local` of a router).
pub fn is_this_machine(base_url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url.trim()) else { return false };
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) => ip.is_loopback(),
        Err(_) => host == "localhost" || host.ends_with(".localhost"),
    }
}

/// A model is free when its id ends in `-free` (chooser.md section 2); no provider reports a price yet.
pub fn is_free_id(id: &str) -> bool {
    id.trim().to_ascii_lowercase().ends_with("-free")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(template: &str, base: &str, machine: Option<crate::config::Machine>) -> crate::ProviderEntry {
        let mut p: crate::ProviderEntry = serde_json::from_value(serde_json::json!({"id": "p", "name": "P", "templateId": template, "api": {"baseUrl": base}})).unwrap();
        p.machine = machine;
        p
    }

    #[test]
    fn a_router_is_local_by_kind_not_by_a_private_address() {
        use crate::config::Machine;
        assert!(is_local(&provider("llama-router", "http://127.0.0.1:41234/v1", Some(Machine::Kagent))));
        assert!(!is_local(&provider("llama-router", "http://192.168.1.20:9931/v1", None)), "a LAN address alone is not the owner's machine");
        assert!(is_local(&provider("llama-router", "http://192.168.1.20:9931/v1", Some(Machine::Own))), "the owner's tick");
        assert!(is_local(&provider("llama-router", "https://gpu.example.com/v1", Some(Machine::Own))), "whatever its address");
        assert!(is_local(&provider("llama-router", "http://localhost:9931/v1", None)) && is_local(&provider("llama-router", "http://[::1]:9931/v1", None)));
        // Every other provider keeps the address rule.
        let still = |template: &str, url: &str, machine| follows_no_redirect(&provider(template, url, machine));
        assert!(still("llama-router", "http://192.168.1.20:9931/v1", None) && still("llama-router", "https://box.example.net/v1", Some(Machine::Own)) && !still("openai", "https://api.openai.com/v1", None));
        assert!(is_local(&provider("ollama", "http://192.168.1.20:11434", None)) && !is_local(&provider("openai", "https://api.openai.com/v1", None)));
        assert!(is_router(&provider("llama-router", "http://x/v1", None)) && is_router(&provider("", "http://x/v1", Some(Machine::Kagent))) && !is_router(&provider("ollama", "http://x", None)));
    }

    #[test]
    fn free_is_the_end_of_the_id() {
        assert!(is_free_id("minimax-m2.5-free") && is_free_id("Big-Pickle-FREE"));
        assert!(!is_free_id("freedom-1") && !is_free_id("gemini-flash"));
    }
}
