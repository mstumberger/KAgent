//! The desk (factory flow part 4, factory.md section 4.7): where the work of a ready ticket starts. Part 3 only calls it.

use super::Ticket;

/// Called once when the voice interview made a ticket that is ready. Nothing starts here yet: part 4 starts the plan run from it.
/// The live model never starts a worker, a plan or a run itself.
pub fn ticket_ready(ticket: &Ticket) {
    tracing::info!(key = %ticket.key, "ticket ready from voice: the desk (factory flow part 4) is not built, nothing starts");
}
