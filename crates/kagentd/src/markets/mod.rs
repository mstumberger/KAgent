//! Market watch (markets.md): a watcher over the owner's own watchlist. Off until the owner switches it on, on the screen. It places no orders,
//! holds no key that can trade and predicts nothing; every text it makes passes `guard::seal`.

#![allow(dead_code)]

pub mod cluster;
pub mod feed_parse;
pub mod feeds;
pub mod fetch;
pub mod settings;
pub mod store;
pub mod types;
pub mod urgency;
pub mod xml;

pub use settings::MarketsSection;
