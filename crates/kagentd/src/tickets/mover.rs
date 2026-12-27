//! Who moved a ticket (factory.md section 12.1, security work): what may start unattended work hangs on it, so it is given by the CALLER in
//! the daemon and never read from a body, a tool's input or a history line. `Tickets::create` and `update` mean `Other`: a caller nobody
//! thought of starts nothing. It is not `By`, the word of the history, which says `owner` for captures and comments too.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mover {
    /// The owner in the window: the handlers of `POST` and `PUT /api/tickets`, behind his token.
    OwnerWindow,
    /// The finished `hand_off` interview, create only. It leaves no record: its ticket is planned at creation (factory.md section 5.1).
    OwnerVoice,
    #[default]
    Other,
}

impl Mover {
    /// May a move by this one leave a record that starts a plan? The only place that says yes.
    pub fn may_start(self) -> bool {
        self == Self::OwnerWindow
    }
}
