//! The Jira mirror of a ticket (tickets.md section 16, I7): the owner makes one Jira issue of one ticket, pushes its summary and
//! description again, and reads the issue back to look at it. Security work: it writes to an outside account of the owner, on his click only.

pub mod http;
pub mod ops;
pub mod record;
pub mod settings;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_ours;
