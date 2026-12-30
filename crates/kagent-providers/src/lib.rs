//! Provider registry, model rules and streaming API adapters.

pub mod adapters;
pub mod caching;
pub mod capabilities;
pub mod client;
pub mod config;
pub mod decide;
pub mod discovery;
pub mod embeddings;
pub mod images;
pub mod in_flight;
pub mod jobs;
pub mod keepalive;
pub mod listing;
pub mod price;
pub mod project_rule;
pub mod local;
pub mod routing;
pub mod server_facts;
pub mod router;
pub mod rules;
pub mod sse;
pub mod store;
pub mod tags;
pub mod usage;
pub mod voice;

pub use client::ProvidersClient;
pub use config::{ApiType, ProviderEntry, Template};
pub use local::{is_local, is_local_url, is_router};
pub use rules::ModelConfig;
pub use store::{split_account, split_ref, ProviderStore, SecretSink};
