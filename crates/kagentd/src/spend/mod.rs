//! The daemon's side of the spend guard (spend.md, security work): the prices from the providers' store, the caps from `settings.spend`,
//! what was spent from the counters and the ledger of `usage.sqlite`. All of it is the daemon's own data; the loop (`kagent_core::agent::
//! spend`) holds every request against it. The page's data is `http.rs`.

pub mod http;
pub mod settings;

use std::sync::{Arc, RwLock};

use kagent_core::agent::spend::rules::{Caps, Spent};
use kagent_core::agent::spend::{Charge, Priced, Spend};
use kagent_core::protocol::Usage;
use kagent_providers::store::price::ModelPrice;
use kagent_providers::ProviderStore;

use crate::settings::Settings;
use crate::usage::UsageHub;

pub struct Guard {
    pub settings: Arc<RwLock<Settings>>,
    pub providers: Arc<ProviderStore>,
    pub usage: Arc<UsageHub>,
}

impl Spend for Guard {
    fn caps(&self) -> Caps {
        self.settings.read().unwrap().spend_config().caps()
    }

    /// A model priced in another currency than the guard's is not converted: the guard cannot see it and the note says why.
    fn price(&self, model_ref: &str) -> Priced {
        let currency = self.settings.read().unwrap().spend_config().currency;
        match self.providers.token_price(model_ref) {
            ModelPrice::Local => Priced::Free,
            ModelPrice::Priced { price, .. } if price.currency == currency => Priced::Input(price.input),
            ModelPrice::Priced { price, .. } => Priced::Unseen(format!("{model_ref} is priced in {} and the spend guard counts {currency}: the spend guard cannot see it", price.currency)),
            ModelPrice::Unpriced => Priced::Unseen(format!("no price is set for {model_ref}: the spend guard cannot see it")),
        }
    }

    /// A price greater than zero in any currency (the guard's or not): such a model has the paid compaction line (compaction.md
    /// section 1). A local model or one with no price: false.
    fn paid(&self, model_ref: &str) -> bool {
        matches!(self.providers.token_price(model_ref), ModelPrice::Priced { price, .. } if price.input > 0)
    }

    fn spent(&self, conversation: &str) -> Spent {
        let currency = self.settings.read().unwrap().spend_config().currency;
        let now = self.usage.now_local();
        Spent { conversation: self.usage.counters.conversation_spent(now, conversation, &currency), day: self.usage.counters.day_spent(now, &currency) }
    }

    fn answered(&self, conversation: &str, model_ref: &str, usage: &Usage) -> Charge {
        let (account, model) = kagent_providers::split_ref(model_ref).unwrap_or(("", model_ref));
        let charge = self.usage.charge_of(account, model, usage);
        self.usage.counters.conversation_charge(self.usage.now_local(), conversation, &charge);
        charge
    }
}

#[cfg(test)]
mod tests;
