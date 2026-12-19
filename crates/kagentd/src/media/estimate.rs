//! What a media call will cost before it is sent (media.md section 8.1): the price of the model, the quantity of the call and the text
//! the card shows. An unknown price is "price unknown", never nothing and never 0.

use kagent_providers::config::Template;
use kagent_providers::price::{money, Price, Quantity, Unit};
use kagent_providers::store::ResolvedModel;
use kagent_providers::voice::catalog::Entry;
use kagent_providers::voice::Kind;

use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Estimate {
    /// No money: a local model with no price of the owner's, or a price of 0 he declared.
    Free,
    /// An amount of a currency, in micro-units (above zero). `note` says what was assumed ("assuming 1024x1024").
    Priced { micro: i64, currency: String, note: Option<String> },
    /// No price is known, or the call's quantity is not: why.
    Unknown { why: String },
}

impl Estimate {
    /// The words of the card: `estimated 0.04 USD`, `price unknown`, `free`.
    pub fn text(&self) -> String {
        match self {
            Self::Free => "free".into(),
            Self::Priced { micro, currency, note } => format!("estimated {}{}", money(*micro, currency), note.as_ref().map(|n| format!(" ({n})")).unwrap_or_default()),
            Self::Unknown { .. } => "price unknown".into(),
        }
    }

    /// For the API: `{"kind": "free"|"priced"|"unknown", "text", "amount", "currency", "why"}`.
    pub fn json(&self) -> serde_json::Value {
        match self {
            Self::Free => serde_json::json!({"kind": "free", "text": self.text()}),
            Self::Priced { micro, currency, .. } => serde_json::json!({"kind": "priced", "text": self.text(), "amount": kagent_providers::price::format_micro(*micro), "currency": currency}),
            Self::Unknown { why } => serde_json::json!({"kind": "unknown", "text": self.text(), "why": why}),
        }
    }

    pub fn is_free(&self) -> bool {
        matches!(self, Self::Free)
    }
}

/// The estimate of a call: `price` is what was found for the model (`None`: nothing), `local` whether it stays on this machine.
pub fn estimate(price: Option<&Price>, local: bool, tool: &str, q: &Quantity, note: Option<String>) -> Estimate {
    let Some(price) = price else {
        return if local { Estimate::Free } else { Estimate::Unknown { why: "no price is set for it".into() } };
    };
    if !price.fits(tool) {
        return Estimate::Unknown { why: format!("its price is per {}, which {tool} cannot use", unit_word(price.unit)) };
    }
    match price.cost(q) {
        Some(0) => Estimate::Free,
        Some(micro) => Estimate::Priced { micro, currency: price.currency.clone(), note },
        None => Estimate::Unknown { why: format!("the {} of this call is not known", unit_word(price.unit)) },
    }
}

fn unit_word(u: Unit) -> &'static str {
    match u {
        Unit::Image => "image",
        Unit::Megapixel => "megapixel",
        Unit::Second => "second of audio",
        Unit::Kchars => "1000 characters",
        Unit::Request => "request",
    }
}

/// The price of an image model, first that says: the owner's (`capabilities.price`), the list's USD per image (a cloud provider only),
/// the template's `mediaPrices`.
pub fn image_price(r: &ResolvedModel, local: bool, templates: &[Template]) -> Option<Price> {
    if let Some(p) = &r.model.capabilities.price {
        return Some(p.clone());
    }
    if !local {
        if let Some(usd) = r.model.details.as_ref().and_then(|d| d.image_price).filter(|p| p.is_finite() && *p >= 0.0) {
            return Price::new(Unit::Image, &format!("{usd:.6}"), "USD").ok();
        }
    }
    templates.iter().find(|t| t.id == r.provider.template_id).and_then(|t| t.media_prices.get(&r.model.id)).cloned()
}

/// The price of a video or music model (media.md section 9.7), first that says: the owner's (`capabilities.price`), the template's
/// `mediaPrices`. The list's `imagePrice` is a price of pictures and is not read here.
pub fn media_price(r: &ResolvedModel, _local: bool, templates: &[Template]) -> Option<Price> {
    if let Some(p) = &r.model.capabilities.price {
        return Some(p.clone());
    }
    templates.iter().find(|t| t.id == r.provider.template_id).and_then(|t| t.media_prices.get(&r.model.id)).cloned()
}

/// The price of a speech provider: the owner's (`settings.media.speechPrices`), then the catalog entry's (a cloud provider only).
pub fn speech_price(settings: &Settings, entry: &Entry, kind: Kind) -> Option<Price> {
    let key = format!("{}:{}", kind.as_str(), entry.id);
    if let Some(p) = settings.media_config().speech_prices.get(&key) {
        return Some(p.clone());
    }
    if entry.local {
        return None;
    }
    match kind {
        Kind::Tts => entry.tts_price.clone(),
        Kind::Stt => entry.stt_price.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn price(unit: Unit, amount: &str) -> Price {
        Price::new(unit, amount, "USD").unwrap()
    }

    #[test]
    fn a_local_model_is_free_a_cloud_one_without_a_price_is_unknown_never_zero() {
        let q = Quantity { images: 1, ..Default::default() };
        assert_eq!(estimate(None, true, "create_image", &q, None), Estimate::Free);
        assert!(matches!(estimate(None, false, "create_image", &q, None), Estimate::Unknown { .. }));
        assert_eq!(estimate(None, false, "create_image", &q, None).text(), "price unknown");
        assert_eq!(estimate(Some(&price(Unit::Image, "0")), false, "create_image", &q, None), Estimate::Free, "declared free");
    }

    #[test]
    fn a_price_gives_the_estimate_of_the_call_and_says_what_it_assumed() {
        let q = Quantity { images: 2, pixels: Some(2 * 1024 * 1024), ..Default::default() };
        let e = estimate(Some(&price(Unit::Image, "0.04")), false, "create_image", &q, None);
        assert_eq!(e.text(), "estimated 0.08 USD");
        let e = estimate(Some(&price(Unit::Megapixel, "0.01")), false, "create_image", &q, Some("assuming 1024x1024".into()));
        assert_eq!(e.text(), "estimated 0.020972 USD (assuming 1024x1024)");
    }

    #[test]
    fn a_unit_the_tool_cannot_use_or_a_quantity_that_is_not_known_is_price_unknown() {
        let q = Quantity { images: 1, ..Default::default() };
        let e = estimate(Some(&price(Unit::Second, "0.01")), false, "create_image", &q, None);
        assert!(matches!(&e, Estimate::Unknown { why } if why.contains("cannot use")), "{e:?}");
        let e = estimate(Some(&price(Unit::Second, "0.01")), true, "transcribe", &q, None);
        assert!(matches!(&e, Estimate::Unknown { why } if why.contains("not known")), "{e:?}");
    }
}
