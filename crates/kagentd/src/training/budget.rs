//! The budget of a run (training.md section 5): a gate in front of every request to the teacher. Before a request it reserves the
//! request's likely cost; after the answer it settles with the real one. A cap that would be crossed pauses the gate for good, and a
//! paused gate never lets a request through.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::types::{BudgetConfig, Pause};

/// What is known about the teacher's price: USD per million tokens, input and output. A local model has no spend.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pricing {
    pub local: bool,
    pub per_million: Option<(f64, f64)>,
}

impl Pricing {
    /// The dollars of an answer from its tokens, when the price is known.
    pub fn cost_of(&self, input: u64, output: u64) -> Option<f64> {
        if self.local {
            return Some(0.0);
        }
        self.per_million.map(|(i, o)| (input as f64 * i + output as f64 * o) / 1_000_000.0)
    }
}

/// The tokens of a request's output are capped at this, so a price gives a true upper bound of its cost.
pub const OUTPUT_CAP: u64 = 4096;

/// Rules of the budget a config and a teacher must meet before a run is made.
pub fn check_config(b: &BudgetConfig, pricing: &Pricing) -> Result<(), String> {
    if pricing.local {
        return Ok(());
    }
    if b.max_usd.is_some() && pricing.per_million.is_none() {
        return Err("this teacher has no listed price, so a dollar cap cannot be kept: give a cap on requests instead".into());
    }
    if b.max_usd.is_none() && b.max_requests.is_none() {
        return Err("a hosted teacher needs a cap: dollars (when its price is listed) or requests".into());
    }
    Ok(())
}

#[derive(Debug)]
pub struct Ticket {
    estimate: f64,
}

#[derive(Debug)]
pub enum Admit {
    Go(Ticket),
    /// The request waits (the rate, or a delay the provider asked for).
    Wait(Duration),
    Paused(Pause),
}

#[derive(Default)]
struct Inner {
    requests: u32,
    spent: f64,
    reserved: f64,
    max_seen: f64,
    unpriced: u32,
    starts: VecDeque<Instant>,
    delay_until: Option<Instant>,
    paused: Option<Pause>,
}

pub struct Gate {
    cfg: BudgetConfig,
    pricing: Pricing,
    inner: Mutex<Inner>,
}

impl Gate {
    /// A gate that continues a run: `requests` and `spent` are what earlier work used.
    pub fn new(cfg: BudgetConfig, pricing: Pricing, requests: u32, spent: f64) -> Self {
        Self { cfg, pricing, inner: Mutex::new(Inner { requests, spent, ..Default::default() }) }
    }

    /// May a request of about `prompt_tokens` start at `now`?
    pub fn admit(&self, now: Instant, prompt_tokens: u64) -> Admit {
        let mut g = self.inner.lock().unwrap();
        if let Some(p) = &g.paused {
            return Admit::Paused(p.clone());
        }
        let implicit = self.cfg.samples.saturating_mul(3).saturating_add(10);
        let cap = self.cfg.max_requests.map_or(implicit, |m| m.min(implicit));
        if g.requests >= cap {
            let why = if self.cfg.max_requests.is_some_and(|m| m <= implicit) { format!("the cap of {cap} requests is reached") } else { format!("{} requests gave too few usable samples: the teacher's answers are being dropped", g.requests) };
            return Self::stop(&mut g, Pause::new("budget-requests", why));
        }
        let estimate = self.estimate(&g, prompt_tokens);
        if let Some(max) = self.cfg.max_usd.filter(|_| !self.pricing.local) {
            if g.spent + g.reserved + estimate >= max {
                let why = format!("the cap of ${max:.2} would be crossed (spent ${:.4})", g.spent);
                return Self::stop(&mut g, Pause::new("budget-dollars", why));
            }
        }
        while g.starts.front().is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60)) {
            g.starts.pop_front();
        }
        if g.starts.len() as u32 >= self.cfg.requests_per_minute {
            let wait = Duration::from_secs(60).saturating_sub(now.duration_since(g.starts[0]));
            return Admit::Wait(wait.max(Duration::from_millis(1)));
        }
        if let Some(until) = g.delay_until.filter(|u| *u > now) {
            return Admit::Wait(until - now);
        }
        g.requests += 1;
        g.starts.push_back(now);
        g.reserved += estimate;
        Admit::Go(Ticket { estimate })
    }

    fn stop(g: &mut Inner, pause: Pause) -> Admit {
        g.paused = Some(pause.clone());
        Admit::Paused(pause)
    }

    fn estimate(&self, g: &Inner, prompt_tokens: u64) -> f64 {
        if self.pricing.local {
            return 0.0;
        }
        match self.pricing.per_million {
            Some((i, o)) => (prompt_tokens as f64 * i + OUTPUT_CAP as f64 * o) / 1_000_000.0,
            None => g.max_seen * 1.5,
        }
    }

    /// The answer came: its cost (reported, or from the price and the tokens; none when unknown).
    pub fn settle(&self, ticket: Ticket, cost: Option<f64>) {
        let mut g = self.inner.lock().unwrap();
        g.reserved = (g.reserved - ticket.estimate).max(0.0);
        match cost {
            Some(c) if c.is_finite() && c >= 0.0 => {
                g.spent += c;
                g.max_seen = g.max_seen.max(c);
            }
            _ => g.unpriced += 1,
        }
    }

    /// The request failed and nothing was billed.
    pub fn release(&self, ticket: Ticket) {
        let mut g = self.inner.lock().unwrap();
        g.reserved = (g.reserved - ticket.estimate).max(0.0);
    }

    /// A provider asked for a delay: no request starts before `until`.
    pub fn delay_until(&self, until: Instant) {
        let mut g = self.inner.lock().unwrap();
        g.delay_until = Some(g.delay_until.map_or(until, |u| u.max(until)));
    }

    /// Stop every later request (a halt from outside).
    pub fn pause(&self, pause: Pause) {
        let mut g = self.inner.lock().unwrap();
        g.paused.get_or_insert(pause);
    }

    pub fn paused(&self) -> Option<Pause> {
        self.inner.lock().unwrap().paused.clone()
    }

    pub fn requests(&self) -> u32 {
        self.inner.lock().unwrap().requests
    }

    pub fn spent(&self) -> (f64, u32) {
        let g = self.inner.lock().unwrap();
        (g.spent, g.unpriced)
    }
}

/// The delay a provider's error message asks for, in seconds: "retry in 12s", "retry after 12", "retry-after: 12", "try again in 2.5 seconds".
pub fn retry_delay(message: &str) -> Option<Duration> {
    let lower = message.to_lowercase();
    for key in ["retry in", "retry after", "retry-after:", "retry-after", "try again in", "retrydelay\":\""] {
        if let Some(at) = lower.find(key) {
            let rest = lower[at + key.len()..].trim_start_matches([' ', ':', '"']);
            let num: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            if let Ok(secs) = num.parse::<f64>() {
                if secs.is_finite() && (0.0..=3600.0).contains(&secs) {
                    return Some(Duration::from_secs_f64(secs));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> BudgetConfig {
        BudgetConfig { samples: 100, max_usd: Some(1.0), max_requests: None, requests_per_minute: 600, concurrency: 1 }
    }

    const PRICE: Pricing = Pricing { local: false, per_million: Some((3.0, 15.0)) };

    fn go(g: &Gate, now: Instant) -> Ticket {
        match g.admit(now, 1000) {
            Admit::Go(t) => t,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_dollar_cap_is_never_crossed_even_with_requests_in_flight() {
        // One request can cost at most (1000 * 3 + 4096 * 15) / 1e6 = 0.0644 dollars: the cap of 1.0 admits 15 in flight, not 16.
        let g = Gate::new(cfg(), PRICE, 0, 0.0);
        let now = Instant::now();
        let mut tickets = Vec::new();
        let mut paused = None;
        for _ in 0..40 {
            match g.admit(now, 1000) {
                Admit::Go(t) => tickets.push(t),
                Admit::Paused(p) => {
                    paused = Some(p);
                    break;
                }
                Admit::Wait(_) => unreachable!(),
            }
        }
        assert_eq!(tickets.len(), 15);
        assert_eq!(paused.unwrap().kind, "budget-dollars");
        // Worst case: every one of them costs its upper bound: still under the cap.
        assert!(tickets.iter().map(|t| t.estimate).sum::<f64>() < 1.0);
        assert!(matches!(g.admit(now, 1000), Admit::Paused(_)), "and it stays paused, whatever is settled");
        for t in tickets {
            g.settle(t, Some(0.0));
        }
        assert!(matches!(g.admit(now, 1000), Admit::Paused(_)), "a paused gate lets nothing through");
    }

    #[test]
    fn the_money_spent_counts_and_a_cheap_run_goes_on() {
        let g = Gate::new(cfg(), PRICE, 0, 0.0);
        let now = Instant::now();
        for _ in 0..30 {
            let t = go(&g, now);
            g.settle(t, Some(0.01));
        }
        assert!((g.spent().0 - 0.30).abs() < 1e-9 && g.requests() == 30 && g.paused().is_none());
        let t = go(&g, now);
        g.settle(t, None);
        assert_eq!(g.spent().1, 1, "an answer with no cost is counted as unpriced");
    }

    #[test]
    fn a_request_cap_pauses_with_its_reason_and_the_next_never_starts() {
        let g = Gate::new(BudgetConfig { max_usd: None, max_requests: Some(3), ..cfg() }, Pricing { local: true, per_million: None }, 0, 0.0);
        let now = Instant::now();
        for _ in 0..3 {
            go(&g, now);
        }
        let Admit::Paused(p) = g.admit(now, 10) else { panic!() };
        assert_eq!(p.kind, "budget-requests");
        assert!(p.message.contains("3 requests"));
        assert_eq!(g.requests(), 3, "the fourth was never counted as started");
    }

    #[test]
    fn a_teacher_that_gives_nothing_usable_hits_the_implicit_cap() {
        let g = Gate::new(BudgetConfig { samples: 10, max_usd: None, max_requests: Some(1000), ..cfg() }, Pricing { local: true, per_million: None }, 0, 0.0);
        let now = Instant::now();
        for _ in 0..40 {
            go(&g, now);
        }
        let Admit::Paused(p) = g.admit(now, 10) else { panic!() };
        assert_eq!(p.kind, "budget-requests");
        assert!(p.message.contains("too few usable samples"));
    }

    #[test]
    fn the_rate_is_a_sliding_minute() {
        let g = Gate::new(BudgetConfig { requests_per_minute: 2, max_usd: None, max_requests: Some(100), ..cfg() }, Pricing { local: true, per_million: None }, 0, 0.0);
        let t0 = Instant::now();
        go(&g, t0);
        go(&g, t0 + Duration::from_secs(10));
        let Admit::Wait(w) = g.admit(t0 + Duration::from_secs(20), 10) else { panic!() };
        assert_eq!(w, Duration::from_secs(40), "until the first start is a minute old");
        go(&g, t0 + Duration::from_secs(60));
        assert!(matches!(g.admit(t0 + Duration::from_secs(61), 10), Admit::Wait(_)), "the second one still counts");
        assert_eq!(g.requests(), 3, "a wait does not start a request");
    }

    #[test]
    fn a_delay_the_provider_asked_for_is_waited_out() {
        let g = Gate::new(BudgetConfig { max_usd: None, max_requests: Some(100), ..cfg() }, Pricing { local: true, per_million: None }, 0, 0.0);
        let t0 = Instant::now();
        g.delay_until(t0 + Duration::from_secs(12));
        let Admit::Wait(w) = g.admit(t0 + Duration::from_secs(2), 10) else { panic!() };
        assert_eq!(w, Duration::from_secs(10));
        go(&g, t0 + Duration::from_secs(12));
    }

    #[test]
    fn a_pause_from_outside_stops_everything_and_a_resumed_gate_keeps_the_counts() {
        let g = Gate::new(cfg(), PRICE, 7, 0.5);
        g.pause(Pause::new("owner", "paused by you"));
        assert!(matches!(g.admit(Instant::now(), 10), Admit::Paused(p) if p.kind == "owner"));
        assert_eq!((g.requests(), g.spent().0), (7, 0.5));
    }

    #[test]
    fn the_config_rules_of_a_price_and_a_cap() {
        let hosted_unpriced = Pricing { local: false, per_million: None };
        assert!(check_config(&cfg(), &hosted_unpriced).unwrap_err().contains("no listed price"));
        assert!(check_config(&BudgetConfig { max_usd: None, max_requests: Some(50), ..cfg() }, &hosted_unpriced).is_ok());
        assert!(check_config(&BudgetConfig { max_usd: None, max_requests: None, ..cfg() }, &PRICE).unwrap_err().contains("needs a cap"));
        assert!(check_config(&BudgetConfig { max_usd: None, max_requests: None, ..cfg() }, &Pricing { local: true, per_million: None }).is_ok());
        assert_eq!(PRICE.cost_of(1_000_000, 1_000_000), Some(18.0));
        assert_eq!(Pricing { local: true, per_million: None }.cost_of(5, 5), Some(0.0));
        assert_eq!(hosted_unpriced.cost_of(5, 5), None);
    }

    #[test]
    fn the_providers_delay_is_read_from_its_words() {
        assert_eq!(retry_delay("rate limited, retry in 12s"), Some(Duration::from_secs(12)));
        assert_eq!(retry_delay("Please retry after 30 seconds"), Some(Duration::from_secs(30)));
        assert_eq!(retry_delay("Retry-After: 2.5"), Some(Duration::from_millis(2500)));
        assert_eq!(retry_delay("{\"retryDelay\":\"7s\"}"), Some(Duration::from_secs(7)));
        assert_eq!(retry_delay("retry in 99999s"), None);
        assert_eq!(retry_delay("boom"), None);
    }
}
