//! Kubernetes clusters, read only (docs/specs/kubernetes.md; security work): the owner lists clusters in `settings.kube`, and the `kube` tool
//! reads them through the owner's own kubectl from a fixed table. Off until the owner adds a cluster and switches it on.

pub mod argv;
pub mod kubeconfig;
pub mod names;
pub mod redact;
pub mod render;
pub mod run;
pub mod settings;
pub mod table;
pub mod text;

#[cfg(test)]
mod argv_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod table_tests;
