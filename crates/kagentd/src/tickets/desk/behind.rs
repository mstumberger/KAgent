//! The records of the queue that a Paired device left with its signed Start (remote.md section 10.2, security work): they start as its work,
//! and they go with it, also when it was revoked while the daemon was down.

use kagent_core::audit::remote::{is_out, Pick, Stay, REVOKED};

use super::queue::{Item, ItemState};
use super::Desk;

impl Desk {
    /// Take the records of a device `pick` names out of the queue. A plan that runs already is stopped as a coder run of the device.
    pub fn withdraw_started_by(&self, pick: Pick<'_>) {
        let Some(q) = self.queue.get() else { return };
        let gone: Vec<Item> = q.change(|d| {
            let (gone, stay) = std::mem::take(&mut d.items).into_iter().partition(|i| pick(i.started_by.as_ref()));
            d.items = stay;
            gone
        });
        for i in gone.iter().filter(|i| i.state != ItemState::Started) {
            self.note(&i.key, &format!("Not planned: {REVOKED}. Click Start or Plan when you want it."));
        }
        if !gone.is_empty() {
            self.wake();
        }
    }

    /// At daemon start, once the Paired devices are known: a record read back from the disk belongs to the stay its device has now, or goes.
    /// Until this ran no record of a device starts (`Queue::adopted`).
    pub fn adopt(&self, stay_of: impl Fn(&str) -> Option<Stay>) {
        let Some(q) = self.queue.get() else { return };
        q.change(|d| {
            for by in d.items.iter_mut().filter_map(|i| i.started_by.as_mut()) {
                by.stay = stay_of(&by.device).unwrap_or_else(|| {
                    let over = Stay::default();
                    over.end();
                    over
                });
            }
        });
        self.withdraw_started_by(&|by| is_out(&by.cloned()));
        q.adopt();
        self.wake();
    }
}
