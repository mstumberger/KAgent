//! The Jira mirror of a ticket (tickets.md section 16, I7): the owner makes one Jira issue of one ticket, pushes its summary and
//! description again, and reads the issue back to look at it. Security work: it writes to an outside account of the owner, on his click only.

pub mod http;
mod ops;
pub mod record;
pub mod settings;

pub(in crate::tickets) use ops::Busy;

/// What the hub asks for before it hands out the issue writes (`Hub::mirror`): only code of this module tree can make one, because its
/// field is private here. So the mirror's writes are reachable from `tickets::jira` alone (its `http.rs`: the owner's routes), whatever
/// imports another module has; the source walks of the tests are a second line.
pub struct Pass(());

impl Pass {
    fn new() -> Self {
        Self(())
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_ours;
