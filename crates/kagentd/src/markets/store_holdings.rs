//! Lots and stops in `markets.sqlite` (markets.md section 14.1). Amounts are counts of 10^-8. Nothing here is logged with a number.

use rusqlite::{params, OptionalExtension};

use super::store::Store;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lot {
    pub id: i64,
    pub ticker: String,
    pub qty: i64,
    pub price: i64,
    pub date: String,
    pub note: String,
}

fn lot(r: &rusqlite::Row<'_>) -> rusqlite::Result<Lot> {
    Ok(Lot { id: r.get(0)?, ticker: r.get(1)?, qty: r.get(2)?, price: r.get(3)?, date: r.get(4)?, note: r.get(5)? })
}

impl Store {
    pub fn lots(&self) -> Vec<Lot> {
        let c = self.conn.lock().unwrap();
        let Ok(mut q) = c.prepare("SELECT id, ticker, qty, price, date, note FROM lots ORDER BY ticker, date, id") else { return Vec::new() };
        let rows = q.query_map([], lot);
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    pub fn lots_of(&self, ticker: &str) -> Vec<Lot> {
        self.lots().into_iter().filter(|l| l.ticker == ticker).collect()
    }

    pub fn lot(&self, id: i64) -> Option<Lot> {
        self.conn.lock().unwrap().query_row("SELECT id, ticker, qty, price, date, note FROM lots WHERE id=?1", params![id], lot).optional().ok().flatten()
    }

    pub fn add_lot(&self, l: &Lot) -> anyhow::Result<i64> {
        let c = self.conn.lock().unwrap();
        c.execute("INSERT INTO lots(ticker, qty, price, date, note) VALUES (?1,?2,?3,?4,?5)", params![l.ticker, l.qty, l.price, l.date, l.note])?;
        Ok(c.last_insert_rowid())
    }

    pub fn replace_lot(&self, l: &Lot) -> anyhow::Result<bool> {
        Ok(self.conn.lock().unwrap().execute("UPDATE lots SET qty=?2, price=?3, date=?4, note=?5 WHERE id=?1", params![l.id, l.qty, l.price, l.date, l.note])? > 0)
    }

    /// Deletes a lot; the stop of an asset with no lot left goes too.
    pub fn delete_lot(&self, id: i64) -> anyhow::Result<bool> {
        let c = self.conn.lock().unwrap();
        let ticker: Option<String> = c.query_row("SELECT ticker FROM lots WHERE id=?1", params![id], |r| r.get(0)).optional()?;
        let Some(t) = ticker else { return Ok(false) };
        c.execute("DELETE FROM lots WHERE id=?1", params![id])?;
        c.execute("DELETE FROM stops WHERE ticker=?1 AND NOT EXISTS (SELECT 1 FROM lots WHERE ticker=?1)", params![t])?;
        Ok(true)
    }

    /// The whole position: its lots and its stop.
    pub fn delete_position(&self, ticker: &str) -> anyhow::Result<bool> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM stops WHERE ticker=?1", params![ticker])?;
        Ok(c.execute("DELETE FROM lots WHERE ticker=?1", params![ticker])? > 0)
    }

    pub fn stop(&self, ticker: &str) -> Option<i64> {
        self.conn.lock().unwrap().query_row("SELECT price FROM stops WHERE ticker=?1", params![ticker], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn set_stop(&self, ticker: &str, price: Option<i64>) -> anyhow::Result<()> {
        let c = self.conn.lock().unwrap();
        match price {
            Some(p) => c.execute("INSERT OR REPLACE INTO stops(ticker, price) VALUES (?1, ?2)", params![ticker, p])?,
            None => c.execute("DELETE FROM stops WHERE ticker=?1", params![ticker])?,
        };
        Ok(())
    }
}
