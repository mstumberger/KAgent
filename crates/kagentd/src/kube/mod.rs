//! Kubernetes clusters, read only (docs/specs/kubernetes.md; security work): the owner lists clusters in `settings.kube`, and the `kube` tool
//! reads them through the owner's own kubectl from a fixed table. Off until the owner adds a cluster and switches it on.

pub mod names;
pub mod settings;

#[cfg(test)]
mod settings_tests;
