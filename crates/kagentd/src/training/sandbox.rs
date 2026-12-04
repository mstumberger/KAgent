//! The sandbox of a check (training.md section 6): code a model wrote is untrusted and is executed here. The module is
//! `kagent_core::sandbox` since H9 (workflows.md section 23), shared with the workflow engine's checks; this name keeps the training
//! validator's paths (`super::sandbox::...`) and its tests as they were.

pub use kagent_core::sandbox::*;
