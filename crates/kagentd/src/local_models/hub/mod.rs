//! The Hugging Face Hub as the model library sees it (local-models.md section 10): the hosts it may
//! reach, a client over the web transport, and the parsers of its answers.

pub mod client;
pub mod hosts;
pub mod repo;
pub mod search;

#[cfg(test)]
pub(crate) mod fake;

pub use client::{Hub, HubError};
