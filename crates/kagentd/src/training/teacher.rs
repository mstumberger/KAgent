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
    pub local: bool,
    #[serde(skip)]
    pub pricing: Pricing,
}

/// The one sentence next to a hosted teacher (training.md section 5, terms). A local teacher gets none.
pub const TERMS: &str = "Some providers' terms forbid training a model on their model's output. Check this provider's terms: it is for you to decide, and KAgent does not block it.";

/// The teacher behind a ref `<provider>::<model>` of the owner's providers.
pub fn lookup(providers: &ProviderStore, model_ref: &str) -> Result<TeacherInfo, String> {
    let r = providers.resolve(model_ref).map_err(|e| format!("{e:#}"))?;
    if !r.provider.enabled {
        return Err(format!("the provider {} is switched off", r.provider.name));
    }
    if r.locked() {
        return Err(format!("{} answers only from its own client", r.model.id));
    }
    let local = kagent_providers::local::is_local_url(&r.provider.api.base_url);
    let details = r.model.details.as_ref();
    let price = details.and_then(|d| Some((d.input_price?, d.output_price?)));
    let free = details.is_some_and(|d| d.free);
    let per_million = if free { Some((0.0, 0.0)) } else { price };
    Ok(TeacherInfo { model_ref: model_ref.to_string(), name: format!("{} / {}", r.provider.name, r.model.id), tools: r.config.supports_tool_call, local, pricing: Pricing { local, per_million } })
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
        let hosted = TeacherInfo { model_ref: "a::b".into(), name: "A / b".into(), tools: true, local: false, pricing: Pricing { local: false, per_million: None } };
        assert!(hosted.terms().unwrap().contains("terms"));
        assert!(TeacherInfo { local: true, ..hosted }.terms().is_none());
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
