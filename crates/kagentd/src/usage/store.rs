//! The counters (usage.md section 2): requests and tokens per provider, model and source, in windows of a minute, a day
//! and a month of the machine's local time, in `<data>/usage.sqlite`. Rows older than 13 months are deleted.

use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Local, Months};
use kagent_core::agent::spend::Charge;
use rusqlite::{params, Connection};
use serde::Serialize;

/// The windows, as the `win` column spells them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    Minute,
    Day,
    Month,
}

impl Window {
    fn name(self) -> &'static str {
        match self {
            Self::Minute => "minute",
            Self::Day => "day",
            Self::Month => "month",
        }
    }

    /// The key of the window `at` falls in: `YYYY-MM-DDTHH:MM`, `YYYY-MM-DD` or `YYYY-MM`.
    pub fn key(self, at: DateTime<Local>) -> String {
        at.format(match self {
            Self::Minute => "%Y-%m-%dT%H:%M",
            Self::Day => "%Y-%m-%d",
            Self::Month => "%Y-%m",
        })
        .to_string()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// The sum of the costs of the window in US dollars: what an answer reported, else the estimate from the model's price (usage.md
    /// section 9); none when no request of the window has a cost in dollars.
    pub cost_usd: Option<f64>,
    /// Requests whose cost is not known (the model has no price): never counted as 0.
    pub unpriced: u64,
    /// Requests whose cost is an estimate from a price, not the provider's report.
    pub estimated: u64,
}

/// The dollars of `micro` millionths when `costed` requests had a cost, else none.
fn dollars(micro: i64, costed: i64) -> Option<f64> {
    (costed > 0).then_some(micro as f64 / 1_000_000.0)
}

/// A request's cost as the columns keep it: `(cost_micro, costed, currency, estimated, unpriced)`. A local model's is 0 with no currency.
fn columns(charge: &Charge) -> (i64, i64, &str, i64, i64) {
    match charge.micro.filter(|m| *m >= 0) {
        Some(m) => (m, 1, charge.currency.as_str(), i64::from(charge.estimated), 0),
        None => (0, 0, "", 0, 1),
    }
}

/// The cost an answer reported in US dollars, as a charge; none reported is unknown.
pub fn reported(cost: Option<f64>) -> Charge {
    match cost.filter(|c| c.is_finite() && *c >= 0.0) {
        Some(c) => Charge { micro: Some((c * 1_000_000.0).round() as i64), currency: "USD".into(), estimated: false },
        None => Charge { micro: None, currency: String::new(), estimated: false },
    }
}

/// The dollars of a window's rows (a local model's free requests have no currency and add 0).
const USD_MICRO: &str = "COALESCE(SUM(CASE WHEN currency IN ('USD','') THEN cost_micro END),0)";
const USD_COSTED: &str = "COALESCE(SUM(CASE WHEN currency IN ('USD','') THEN costed END),0)";

/// What one model used today and this month.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelTotals {
    pub model: String,
    pub today: Totals,
    pub month: Totals,
}

/// The parts of a prompt the provider read from and wrote to its cache, in tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cache {
    pub read: u64,
    pub write: u64,
}

/// One day of one account, model and source (`Counters::days`).
#[derive(Debug, Clone, PartialEq)]
pub struct DayRow {
    pub day: String,
    pub provider: String,
    pub model: String,
    pub source: String,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: Option<f64>,
    /// The part of `input_tokens` read from and written to the provider's cache.
    pub cache: Cache,
    /// The cost in `currency` (none: no request of the row had one), how many of the requests are estimates and how many unknown.
    pub cost: Option<f64>,
    pub currency: String,
    pub estimated: u64,
    pub unpriced: u64,
}

pub struct Counters {
    pub(super) conn: Mutex<Connection>,
}

impl Counters {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::with(Connection::open(path)?)
    }

    /// Counters kept in memory: when the file cannot be opened, and in tests.
    pub fn memory() -> anyhow::Result<Self> {
        Self::with(Connection::open_in_memory()?)
    }

    fn with(conn: Connection) -> anyhow::Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS usage(
               win TEXT NOT NULL, start TEXT NOT NULL, provider TEXT NOT NULL, model TEXT NOT NULL, source TEXT NOT NULL,
               requests INTEGER NOT NULL, input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL,
               PRIMARY KEY(win, start, provider, model, source)) WITHOUT ROWID;",
        )?;
        // The cost the answers reported (usage.md section 9): a file of before has none of the columns.
        let has = |name: &str| conn.query_row("SELECT COUNT(*) FROM pragma_table_info('usage') WHERE name=?1", params![name], |r| r.get::<_, i64>(0)).map(|n| n > 0);
        if !has("cost_micro")? {
            conn.execute_batch("ALTER TABLE usage ADD COLUMN cost_micro INTEGER NOT NULL DEFAULT 0; ALTER TABLE usage ADD COLUMN costed INTEGER NOT NULL DEFAULT 0;")?;
        }
        // The parts of the prompt read from and written to the provider's cache (context.md section 6.4): old rows keep 0.
        if !has("cache_read_tokens")? {
            conn.execute_batch("ALTER TABLE usage ADD COLUMN cache_read_tokens INTEGER NOT NULL DEFAULT 0; ALTER TABLE usage ADD COLUMN cache_write_tokens INTEGER NOT NULL DEFAULT 0;")?;
        }
        // The currency of `cost_micro`, and the requests whose cost is an estimate or unknown (spend.md section 2). Old rows: reported
        // costs only, in dollars.
        if !has("currency")? {
            conn.execute_batch(
                "ALTER TABLE usage ADD COLUMN currency TEXT NOT NULL DEFAULT ''; ALTER TABLE usage ADD COLUMN estimated INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE usage ADD COLUMN unpriced INTEGER NOT NULL DEFAULT 0; UPDATE usage SET currency='USD' WHERE costed>0;",
            )?;
        }
        // The jobs first (media.md section 9.2): the sweep of held rows in `media_spend::init` keeps the hold of a live job.
        super::media_jobs::init(&conn, chrono::Utc::now().timestamp_millis())?;
        super::media_spend::init(&conn)?;
        super::media_jobs::record_lost_unpriced(&conn, chrono::Local::now())?;
        super::spend_ledger::init(&conn)?;
        super::live_sessions::init(&conn)?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    /// One answered request: added to the minute, the day and the month of `at`.
    /// `cost`: what the answer said it cost in US dollars, if it said (kept in millionths of a dollar); `None` is unknown.
    pub fn record(&self, at: DateTime<Local>, provider: &str, model: &str, source: &str, input: u64, output: u64, cost: Option<f64>) -> anyhow::Result<()> {
        self.record_cached(at, provider, model, source, (input, output), Cache::default(), &reported(cost))
    }

    /// `record` with the parts of `input` the provider read from and wrote to its prompt cache, and the request's cost (spend.md
    /// section 2). A row keeps one currency: a cost in another (the owner changed the model's currency within the window) is counted
    /// as unknown, never added to a sum of another currency.
    pub fn record_cached(&self, at: DateTime<Local>, provider: &str, model: &str, source: &str, (input, output): (u64, u64), cache: Cache, charge: &Charge) -> anyhow::Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        let (micro, costed, currency, estimated, unpriced) = columns(charge);
        const SAME: &str = "(excluded.currency='' OR usage.currency='' OR usage.currency=excluded.currency)";
        for w in [Window::Minute, Window::Day, Window::Month] {
            tx.execute(
                &format!(
                    "INSERT INTO usage(win,start,provider,model,source,requests,input_tokens,output_tokens,cost_micro,costed,cache_read_tokens,cache_write_tokens,currency,estimated,unpriced)
                     VALUES(?1,?2,?3,?4,?5,1,?6,?7,?8,?9,?10,?11,?12,?13,?14)
                     ON CONFLICT(win,start,provider,model,source) DO UPDATE SET requests=requests+1, input_tokens=input_tokens+excluded.input_tokens, output_tokens=output_tokens+excluded.output_tokens,
                       cost_micro=cost_micro+CASE WHEN {SAME} THEN excluded.cost_micro ELSE 0 END, costed=costed+CASE WHEN {SAME} THEN excluded.costed ELSE 0 END,
                       estimated=estimated+CASE WHEN {SAME} THEN excluded.estimated ELSE 0 END, unpriced=unpriced+excluded.unpriced+CASE WHEN {SAME} THEN 0 ELSE excluded.costed END,
                       currency=CASE WHEN usage.currency='' THEN excluded.currency ELSE usage.currency END,
                       cache_read_tokens=cache_read_tokens+excluded.cache_read_tokens, cache_write_tokens=cache_write_tokens+excluded.cache_write_tokens"
                ),
                params![w.name(), w.key(at), provider, model, source, input as i64, output as i64, micro, costed, cache.read as i64, cache.write as i64, currency, estimated, unpriced],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// What `provider` used in the window of `at`, all models and sources.
    pub fn totals(&self, provider: &str, window: Window, at: DateTime<Local>) -> Totals {
        let c = self.conn.lock().unwrap();
        c.query_row(
            &format!("SELECT COALESCE(SUM(requests),0), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0), {USD_MICRO}, {USD_COSTED}, COALESCE(SUM(unpriced),0), COALESCE(SUM(estimated),0) FROM usage WHERE win=?1 AND start=?2 AND provider=?3"),
            params![window.name(), window.key(at), provider],
            |r| {
                Ok(Totals {
                    requests: r.get::<_, i64>(0)? as u64,
                    input_tokens: r.get::<_, i64>(1)? as u64,
                    output_tokens: r.get::<_, i64>(2)? as u64,
                    cost_usd: dollars(r.get(3)?, r.get(4)?),
                    unpriced: r.get::<_, i64>(5)? as u64,
                    estimated: r.get::<_, i64>(6)? as u64,
                })
            },
        )
        .unwrap_or_default()
    }

    /// Today's and this month's totals per model of `provider`, the busiest month first.
    pub fn per_model(&self, provider: &str, at: DateTime<Local>) -> Vec<ModelTotals> {
        let c = self.conn.lock().unwrap();
        let (day, month) = (Window::Day.key(at), Window::Month.key(at));
        let mut st = match c.prepare(
            "SELECT model,
               COALESCE(SUM(CASE WHEN win='day' AND start=?2 THEN requests END),0), COALESCE(SUM(CASE WHEN win='day' AND start=?2 THEN input_tokens END),0), COALESCE(SUM(CASE WHEN win='day' AND start=?2 THEN output_tokens END),0),
               COALESCE(SUM(CASE WHEN win='month' AND start=?3 THEN requests END),0), COALESCE(SUM(CASE WHEN win='month' AND start=?3 THEN input_tokens END),0), COALESCE(SUM(CASE WHEN win='month' AND start=?3 THEN output_tokens END),0),
               COALESCE(SUM(CASE WHEN win='day' AND start=?2 AND currency IN ('USD','') THEN cost_micro END),0), COALESCE(SUM(CASE WHEN win='day' AND start=?2 AND currency IN ('USD','') THEN costed END),0),
               COALESCE(SUM(CASE WHEN win='month' AND start=?3 AND currency IN ('USD','') THEN cost_micro END),0), COALESCE(SUM(CASE WHEN win='month' AND start=?3 AND currency IN ('USD','') THEN costed END),0),
               COALESCE(SUM(CASE WHEN win='day' AND start=?2 THEN unpriced END),0), COALESCE(SUM(CASE WHEN win='day' AND start=?2 THEN estimated END),0),
               COALESCE(SUM(CASE WHEN win='month' AND start=?3 THEN unpriced END),0), COALESCE(SUM(CASE WHEN win='month' AND start=?3 THEN estimated END),0)
             FROM usage WHERE provider=?1 AND ((win='day' AND start=?2) OR (win='month' AND start=?3)) GROUP BY model",
        ) {
            Ok(st) => st,
            Err(_) => return Vec::new(),
        };
        let n = |r: &rusqlite::Row, i: usize| r.get::<_, i64>(i).map(|v| v as u64);
        let rows = st.query_map(params![provider, day, month], |r| {
            Ok(ModelTotals {
                model: r.get(0)?,
                today: Totals { requests: n(r, 1)?, input_tokens: n(r, 2)?, output_tokens: n(r, 3)?, cost_usd: dollars(r.get(7)?, r.get(8)?), unpriced: n(r, 11)?, estimated: n(r, 12)? },
                month: Totals { requests: n(r, 4)?, input_tokens: n(r, 5)?, output_tokens: n(r, 6)?, cost_usd: dollars(r.get(9)?, r.get(10)?), unpriced: n(r, 13)?, estimated: n(r, 14)? },
            })
        });
        let mut out: Vec<ModelTotals> = rows.map(|rows| rows.flatten().collect()).unwrap_or_default();
        out.sort_by(|a, b| b.month.requests.cmp(&a.month.requests).then(a.model.cmp(&b.model)));
        out
    }

    /// The day rows from `from` to `to` (both `YYYY-MM-DD`, inclusive), oldest first: one for each day, provider (account), model and source.
    /// Speech (`voice:<id>` providers) is not a model's and stays out.
    pub fn days(&self, from: &str, to: &str) -> Vec<DayRow> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare(
            "SELECT start, provider, model, source, requests, input_tokens, output_tokens, cost_micro, costed, cache_read_tokens, cache_write_tokens, currency, estimated, unpriced FROM usage
             WHERE win='day' AND start>=?1 AND start<=?2 AND provider NOT LIKE 'voice:%' ORDER BY start, provider, model, source",
        ) else {
            return Vec::new();
        };
        let rows = st.query_map(params![from, to], |r| {
            let currency: String = r.get(11)?;
            let cost = dollars(r.get(7)?, r.get(8)?);
            Ok(DayRow {
                day: r.get(0)?,
                provider: r.get(1)?,
                model: r.get(2)?,
                source: r.get(3)?,
                requests: r.get::<_, i64>(4)? as u64,
                input_tokens: r.get::<_, i64>(5)? as u64,
                output_tokens: r.get::<_, i64>(6)? as u64,
                cost_usd: cost.filter(|_| currency == "USD" || currency.is_empty()),
                cache: Cache { read: r.get::<_, i64>(9)? as u64, write: r.get::<_, i64>(10)? as u64 },
                cost,
                currency,
                estimated: r.get::<_, i64>(12)? as u64,
                unpriced: r.get::<_, i64>(13)? as u64,
            })
        });
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Rows older than 13 months. Returns how many went.
    pub fn prune(&self, now: DateTime<Local>) -> usize {
        let Some(cutoff) = now.checked_sub_months(Months::new(13)) else { return 0 };
        let c = self.conn.lock().unwrap();
        // The media ledger (media.md section 8.3) goes with them.
        let _ = c.execute("DELETE FROM media_spend WHERE day<?1", params![Window::Day.key(cutoff)]);
        let _ = c.execute("DELETE FROM media_made WHERE day<?1", params![Window::Day.key(cutoff)]);
        Self::prune_ledger(&c, &Window::Day.key(cutoff));
        Self::prune_live(&c, &Window::Day.key(cutoff));
        [Window::Minute, Window::Day, Window::Month]
            .iter()
            .map(|w| c.execute("DELETE FROM usage WHERE win=?1 AND start<?2", params![w.name(), w.key(cutoff)]).unwrap_or(0))
            .sum()
    }

    /// Per source: how many requests of `provider` today (for the tests and the tool).
    #[cfg(test)]
    pub fn by_source(&self, provider: &str, at: DateTime<Local>) -> Vec<(String, u64)> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT source, SUM(requests) FROM usage WHERE win='day' AND start=?1 AND provider=?2 GROUP BY source ORDER BY source").unwrap();
        st.query_map(params![Window::Day.key(at), provider], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))).unwrap().flatten().collect()
    }

    #[cfg(test)]
    pub fn rows(&self, window: Window) -> usize {
        self.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM usage WHERE win=?1", params![window.name()], |r| r.get::<_, i64>(0)).unwrap_or(0) as usize
    }
}
