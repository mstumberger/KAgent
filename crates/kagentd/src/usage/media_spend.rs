//! The ledger of what media calls spent (media.md section 8.3): the table `media_spend` of `usage.sqlite`, on the same connection and the
//! same local-time windows as the counters. A call is `held` (reserved with its estimate) before it is sent and `done` after, with what
//! was charged or, when the provider does not say, the estimate marked `estimated`. Both count as spent.

use chrono::{DateTime, Local};
use rusqlite::{params, Connection, OptionalExtension};

use super::store::{Counters, Window};

/// Who a reservation is for: kept in the row so the page and a report can say what the money went to.
#[derive(Debug, Clone, Default)]
pub struct SpendMeta {
    pub kind: String,
    pub provider: String,
    pub model: String,
    pub source: String,
    pub session: String,
}

/// Which window a reservation would pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Day,
    Month,
    /// The conversation's own limit.
    Conversation,
}

/// A limit that would be passed: its size, what is spent in the window and the part of that which is an estimate (micro-units).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Over {
    pub which: Which,
    pub limit: i64,
    pub spent: i64,
    pub estimated: i64,
}

/// What a window of one currency has spent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spent {
    pub micro: i64,
    /// The part of `micro` that is an estimate (held, or settled with no charged amount).
    pub estimated: i64,
}

pub(super) fn init(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS media_spend(
           id INTEGER PRIMARY KEY AUTOINCREMENT, day TEXT NOT NULL, month TEXT NOT NULL, currency TEXT NOT NULL, micro INTEGER NOT NULL,
           state TEXT NOT NULL, estimated INTEGER NOT NULL, kind TEXT NOT NULL, provider TEXT NOT NULL, model TEXT NOT NULL,
           source TEXT NOT NULL, session TEXT NOT NULL, at TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS media_spend_day ON media_spend(day, currency);
         CREATE INDEX IF NOT EXISTS media_spend_month ON media_spend(month, currency);
         CREATE TABLE IF NOT EXISTS media_made(id INTEGER PRIMARY KEY AUTOINCREMENT, day TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL, at TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS media_made_session ON media_made(session);",
    )?;
    // A hold left by a crash may have been sent: it becomes spent. The hold of a media job that is still running is kept (section 9.2).
    conn.execute(&format!("UPDATE media_spend SET state='done', estimated=1 WHERE state='held' AND id NOT IN ({})", super::media_jobs::LIVE_HOLDS), [])?;
    Ok(())
}

fn window_sum(c: &Connection, col: &str, key: &str, currency: &str) -> rusqlite::Result<Spent> {
    c.query_row(
        &format!("SELECT COALESCE(SUM(micro),0), COALESCE(SUM(CASE WHEN estimated=1 THEN micro ELSE 0 END),0) FROM media_spend WHERE {col}=?1 AND currency=?2"),
        params![key, currency],
        |r| Ok(Spent { micro: r.get(0)?, estimated: r.get(1)? }),
    )
}

impl Counters {
    /// Holds `micro` of `currency` for a call that is about to be sent, if it fits under `day` and `month` (the day is checked first).
    /// Check and insert are one transaction under the connection's lock, so two calls at once cannot both pass a limit that fits one.
    pub fn spend_reserve(&self, at: DateTime<Local>, currency: &str, micro: i64, day: Option<i64>, month: Option<i64>, conversation: Option<i64>, meta: &SpendMeta) -> Result<i64, Over> {
        let mut c = self.conn.lock().unwrap();
        let (dk, mk) = (Window::Day.key(at), Window::Month.key(at));
        let tx = c.transaction().map_err(|_| Over { which: Which::Day, limit: 0, spent: 0, estimated: 0 })?;
        for (which, col, key, limit) in [(Which::Day, "day", &dk, day), (Which::Month, "month", &mk, month)] {
            let Some(limit) = limit else { continue };
            let spent = window_sum(&tx, col, key, currency).unwrap_or_default();
            if spent.micro.saturating_add(micro) > limit {
                return Err(Over { which, limit, spent: spent.micro, estimated: spent.estimated });
            }
        }
        if let Some(limit) = conversation {
            let spent = tx
                .query_row("SELECT COALESCE(SUM(micro),0), COALESCE(SUM(CASE WHEN estimated=1 THEN micro ELSE 0 END),0) FROM media_spend WHERE session=?1 AND currency=?2", params![meta.session, currency], |r| Ok(Spent { micro: r.get(0)?, estimated: r.get(1)? }))
                .unwrap_or_default();
            if spent.micro.saturating_add(micro) > limit {
                return Err(Over { which: Which::Conversation, limit, spent: spent.micro, estimated: spent.estimated });
            }
        }
        tx.execute(
            "INSERT INTO media_spend(day,month,currency,micro,state,estimated,kind,provider,model,source,session,at) VALUES(?1,?2,?3,?4,'held',1,?5,?6,?7,?8,?9,?10)",
            params![dk, mk, currency, micro, meta.kind, meta.provider, meta.model, meta.source, meta.session, at.to_rfc3339()],
        )
        .map_err(|_| Over { which: Which::Day, limit: 0, spent: 0, estimated: 0 })?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(|_| Over { which: Which::Day, limit: 0, spent: 0, estimated: 0 })?;
        Ok(id)
    }

    /// Counts one call of `meta.session` if the conversation has made fewer than `limit` (`None`: no limit, still counted). Check and insert are one transaction.
    /// `Err((limit, made))` when it is at the limit.
    pub fn made_reserve(&self, at: DateTime<Local>, limit: Option<u32>, meta: &SpendMeta) -> Result<i64, (u32, u32)> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction().map_err(|_| (0, 0))?;
        let made: u32 = tx.query_row("SELECT COUNT(*) FROM media_made WHERE session=?1", params![meta.session], |r| r.get(0)).unwrap_or(0);
        if let Some(limit) = limit.filter(|l| made >= *l) {
            return Err((limit, made));
        }
        tx.execute("INSERT INTO media_made(day,session,kind,at) VALUES(?1,?2,?3,?4)", params![Window::Day.key(at), meta.session, meta.kind, at.to_rfc3339()]).map_err(|_| (0, 0))?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(|_| (0, 0))?;
        Ok(id)
    }

    /// The call gave nothing: it is not counted.
    pub fn made_release(&self, id: i64) {
        let c = self.conn.lock().unwrap();
        let _ = c.execute("DELETE FROM media_made WHERE id=?1", params![id]);
    }

    /// The call ended well: the row is `done` with `micro` (what was charged, or the estimate when `estimated`).
    pub fn spend_settle(&self, id: i64, micro: i64, estimated: bool) {
        let c = self.conn.lock().unwrap();
        let _ = c.execute("UPDATE media_spend SET state='done', micro=?2, estimated=?3 WHERE id=?1", params![id, micro, estimated]);
    }

    /// The call gave nothing: nothing is charged, the hold goes.
    pub fn spend_release(&self, id: i64) {
        let c = self.conn.lock().unwrap();
        let _ = c.execute("DELETE FROM media_spend WHERE id=?1 AND state='held'", params![id]);
    }

    /// A call that ran with no known price (and no budget to keep): a `done` row of no currency and no amount.
    pub fn spend_unpriced(&self, at: DateTime<Local>, meta: &SpendMeta) {
        let c = self.conn.lock().unwrap();
        let _ = c.execute(
            "INSERT INTO media_spend(day,month,currency,micro,state,estimated,kind,provider,model,source,session,at) VALUES(?1,?2,'',0,'done',1,?3,?4,?5,?6,?7,?8)",
            params![Window::Day.key(at), Window::Month.key(at), meta.kind, meta.provider, meta.model, meta.source, meta.session, at.to_rfc3339()],
        );
    }

    /// What `currency` has spent today and this month.
    pub fn spend_totals(&self, at: DateTime<Local>, currency: &str) -> (Spent, Spent) {
        let c = self.conn.lock().unwrap();
        (window_sum(&c, "day", &Window::Day.key(at), currency).unwrap_or_default(), window_sum(&c, "month", &Window::Month.key(at), currency).unwrap_or_default())
    }

    /// The currencies with spend this month, in order (the unpriced rows have none).
    pub fn spend_currencies(&self, at: DateTime<Local>) -> Vec<String> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT DISTINCT currency FROM media_spend WHERE month=?1 AND currency<>'' ORDER BY currency") else { return Vec::new() };
        st.query_map(params![Window::Month.key(at)], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// How many calls ran with no known price today and this month.
    pub fn spend_unpriced_counts(&self, at: DateTime<Local>) -> (u64, u64) {
        let c = self.conn.lock().unwrap();
        let count = |col: &str, key: String| c.query_row(&format!("SELECT COUNT(*) FROM media_spend WHERE {col}=?1 AND currency=''"), params![key], |r| r.get::<_, i64>(0)).optional().ok().flatten().unwrap_or(0) as u64;
        (count("day", Window::Day.key(at)), count("month", Window::Month.key(at)))
    }
}
