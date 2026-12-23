//! Moving an existing Ollama install to llama.cpp (local-models.md section 13D; security work and a migration): Ollama's models on disk
//! are read as data (`store`) and made available to KAgent's router by hard link, references follow only after the router loaded each
//! file, and every step is journaled and can be undone. Only the owner's click on the page starts it.

pub mod store;

#[cfg(test)]
pub(crate) mod fake_store;
#[cfg(test)]
mod tests_store;
