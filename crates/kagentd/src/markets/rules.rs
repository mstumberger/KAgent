//! The owner's rules about prices (markets.md section 13): the rule, its validation, its words, its text form, and the file `<config>/market-rules.json`.
//! Pure apart from the file. The conditions themselves are `measure.rs`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::texts::price;

pub const MAX_RULES: usize = 100;
pub const MAX_PER_ASSET: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    Drawdown,
    Fall,
    Rise,
    PriceBelow,
    PriceAbove,
    BelowAverage,
    AboveAverage,
    VolatilityRatio,
    VolumeRatio,
    PositionGainPct,
    PositionGainMoney,
    StopDistance,
}

pub const ALL: [Condition; 12] = [
    Condition::Drawdown,
    Condition::Fall,
    Condition::Rise,
    Condition::PriceBelow,
    Condition::PriceAbove,
    Condition::BelowAverage,
    Condition::AboveAverage,
    Condition::VolatilityRatio,
    Condition::VolumeRatio,
    Condition::PositionGainPct,
    Condition::PositionGainMoney,
    Condition::StopDistance,
];

impl Condition {
    pub fn name(self) -> &'static str {
        match self {
            Self::Drawdown => "drawdown",
            Self::Fall => "fall",
            Self::Rise => "rise",
            Self::PriceBelow => "price_below",
            Self::PriceAbove => "price_above",
            Self::BelowAverage => "below_average",
            Self::AboveAverage => "above_average",
            Self::VolatilityRatio => "volatility_ratio",
            Self::VolumeRatio => "volume_ratio",
            Self::PositionGainPct => "position_gain_pct",
            Self::PositionGainMoney => "position_gain_money",
            Self::StopDistance => "stop_distance",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        ALL.iter().copied().find(|c| c.name() == word)
    }

    /// A rule on the owner's holdings (markets.md 14.5): it reads his position, not only the price.
    pub fn is_position(self) -> bool {
        matches!(self, Self::PositionGainPct | Self::PositionGainMoney | Self::StopDistance)
    }

    /// The sentence for a `value` the condition refuses, or none. Positions take a sign (a gain or a loss); the rest use `value_range`.
    fn value_problem(self, v: f64) -> Option<String> {
        let c = self.name();
        let sign_ok = |lo: f64, hi: f64| v.is_finite() && v.abs() >= lo && v.abs() <= hi;
        match self {
            Self::PositionGainPct if !(sign_ok(0.5, 1000.0) && v >= -95.0) => Some(format!("value for {c} is 0.5 to 1000 (a gain) or -95 to -0.5 (a loss), in percent")),
            Self::PositionGainMoney if !sign_ok(0.01, 1e12) => Some(format!("value for {c} is 0.01 to 1e12 (a gain) or -1e12 to -0.01 (a loss)")),
            Self::PositionGainPct | Self::PositionGainMoney => None,
            _ => {
                let (lo, hi, what) = self.value_range();
                if v.is_finite() && v >= lo && v <= hi {
                    return None;
                }
                Some(if what.starts_with("a price") { format!("value for {c} is a price above 0") } else { format!("value for {c} is {} to {} ({what})", num(lo), num(hi)) })
            }
        }
    }

    /// The range of `value` and what it is.
    fn value_range(self) -> (f64, f64, &'static str) {
        match self {
            Self::Drawdown | Self::Fall => (0.5, 95.0, "percent"),
            Self::Rise => (0.5, 1000.0, "percent"),
            Self::PriceBelow | Self::PriceAbove => (f64::MIN_POSITIVE, 1e12, "a price above 0"),
            Self::BelowAverage => (0.0, 95.0, "percent"),
            Self::AboveAverage => (0.0, 1000.0, "percent"),
            Self::VolatilityRatio => (1.1, 20.0, "times"),
            Self::VolumeRatio => (1.1, 100.0, "times"),
            Self::StopDistance => (0.0, 50.0, "percent"),
            Self::PositionGainPct | Self::PositionGainMoney => (0.0, 0.0, ""),
        }
    }

    /// The range of `days`; none for the price lines.
    pub fn days_range(self) -> Option<(u32, u32)> {
        match self {
            Self::PriceBelow | Self::PriceAbove | Self::PositionGainPct | Self::PositionGainMoney | Self::StopDistance => None,
            Self::Fall | Self::Rise => Some((1, 400)),
            Self::Drawdown | Self::BelowAverage | Self::AboveAverage => Some((2, 400)),
            Self::VolatilityRatio => Some((5, 200)),
            Self::VolumeRatio => Some((2, 200)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub ticker: String,
    pub condition: Condition,
    #[serde(default)]
    pub value: f64,
    #[serde(default)]
    pub days: u32,
    #[serde(default = "day")]
    pub cooldown_hours: u32,
    /// Off until the owner switches it on.
    #[serde(default)]
    pub enabled: bool,
}

fn day() -> u32 {
    24
}

fn num(v: f64) -> String {
    format!("{v}")
}

impl Rule {
    /// The rule as a sentence made from its fields only (never from a feed or a provider's name).
    pub fn words(&self) -> String {
        let (t, v, d) = (&self.ticker, num(self.value), self.days);
        match self.condition {
            Condition::Drawdown => format!("{t} is at least {v} % below its highest close of the last {d} days"),
            Condition::Fall => format!("{t} is at least {v} % lower than its close {d} days ago"),
            Condition::Rise => format!("{t} is at least {v} % higher than its close {d} days ago"),
            Condition::PriceBelow => format!("{t} is at or under {}", price(self.value)),
            Condition::PriceAbove => format!("{t} is at or over {}", price(self.value)),
            Condition::BelowAverage if self.value == 0.0 => format!("{t} is under the average close of the last {d} days"),
            Condition::BelowAverage => format!("{t} is at least {v} % under the average close of the last {d} days"),
            Condition::AboveAverage if self.value == 0.0 => format!("{t} is over the average close of the last {d} days"),
            Condition::AboveAverage => format!("{t} is at least {v} % over the average close of the last {d} days"),
            Condition::VolatilityRatio => format!("the daily changes of {t} over {d} days vary at least {v} times as much as in the {d} days before"),
            Condition::VolumeRatio => format!("the volume of {t} on the last closed day is at least {v} times the average of the {d} days before it"),
            Condition::PositionGainPct => format!("your {t} position is at least {} % {} its cost", num(self.value.abs()), if self.value < 0.0 { "below" } else { "above" }),
            Condition::PositionGainMoney => format!("your {t} position is at least {} {} its cost", price(self.value.abs()), if self.value < 0.0 { "below" } else { "above" }),
            Condition::StopDistance if self.value == 0.0 => format!("{t} is at or under your stop"),
            Condition::StopDistance => format!("{t} is at or within {v} % above your stop"),
        }
    }

    /// The text form: `ETH drawdown 20% 90d`, with `cooldown 48h` when it is not the default.
    pub fn text(&self) -> String {
        let mut out = format!("{} {}", self.ticker, self.condition.name());
        let unit = match self.condition {
            Condition::VolatilityRatio | Condition::VolumeRatio => "x",
            Condition::PriceBelow | Condition::PriceAbove | Condition::PositionGainMoney => "",
            _ => "%",
        };
        out.push_str(&format!(" {}{unit}", num(self.value)));
        if self.days > 0 {
            out.push_str(&format!(" {}d", self.days));
        }
        if self.cooldown_hours != 24 {
            out.push_str(&format!(" cooldown {}h", self.cooldown_hours));
        }
        out
    }

    /// Refuses what the table of section 13.2 refuses, with the sentence that names the field. `tickers` are the watchlist's.
    pub fn check(&self, tickers: &[String]) -> Result<(), String> {
        let n = self.name.trim().chars().count();
        if !(1..=60).contains(&n) {
            return Err("give a name of 1 to 60 characters".into());
        }
        if self.name.chars().any(char::is_control) {
            return Err("the name has a control character".into());
        }
        if !tickers.contains(&self.ticker) {
            return Err(format!("{} is not on the watchlist", self.ticker));
        }
        let c = self.condition.name();
        if let Some(why) = self.condition.value_problem(self.value) {
            return Err(why);
        }
        match self.condition.days_range() {
            None if self.days != 0 => return Err(format!("{c} has no window: leave days out")),
            Some((a, b)) if self.days < a || self.days > b => return Err(format!("days for {c} is {a} to {b}")),
            _ => {}
        }
        if !(1..=720).contains(&self.cooldown_hours) {
            return Err("cooldown is 1 to 720 hours".into());
        }
        Ok(())
    }

    /// The rule of the text form (`id` empty, off). Only the shape is checked here; `check` does the rest.
    pub fn parse_text(text: &str) -> Result<Self, String> {
        let shape = || "read it as: TICKER condition value [Nd] [cooldown Nh]; for example ETH drawdown 20% 90d".to_string();
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.len() < 2 {
            return Err(shape());
        }
        let ticker = words[0].trim_start_matches('$').to_uppercase();
        let condition = Condition::parse(&words[1].to_lowercase()).ok_or_else(|| format!("condition: one of {}", ALL.iter().map(|c| c.name()).collect::<Vec<_>>().join(", ")))?;
        let (mut value, mut days, mut cooldown) = (None, 0u32, 24u32);
        let mut i = 2;
        while i < words.len() {
            let w = words[i].to_lowercase();
            if w == "cooldown" {
                cooldown = words.get(i + 1).and_then(|n| n.trim_end_matches('h').parse().ok()).ok_or_else(shape)?;
                i += 2;
                continue;
            }
            match w.strip_suffix('d').map(str::parse::<u32>) {
                Some(Ok(d)) => days = d,
                _ => value = Some(w.trim_end_matches(['%', 'x']).replace(',', "").parse::<f64>().map_err(|_| shape())?),
            }
            i += 1;
        }
        let value = match (value, condition) {
            (Some(v), _) => v,
            (None, Condition::BelowAverage | Condition::AboveAverage) => 0.0,
            (None, _) => return Err(format!("{} needs a value; {}", condition.name(), shape())),
        };
        if days == 0 && condition.days_range().is_some() {
            return Err(format!("{} needs a window: add for example 90d", condition.name()));
        }
        Ok(Rule { id: String::new(), name: "ad hoc".into(), ticker, condition, value, days, cooldown_hours: cooldown, enabled: false })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RulesFile {
    pub schema_version: u32,
    pub rules: Vec<Rule>,
}

impl Default for RulesFile {
    fn default() -> Self {
        Self { schema_version: 1, rules: Vec::new() }
    }
}

pub fn path(config_dir: &Path) -> PathBuf {
    config_dir.join("market-rules.json")
}

/// The file, or no rules when there is none or it cannot be read.
pub fn load(config_dir: &Path) -> RulesFile {
    std::fs::read(path(config_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(config_dir: &Path, file: &RulesFile) -> Result<(), String> {
    let tmp = path(config_dir).with_extension("tmp");
    let body = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(config_dir).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, path(config_dir))).map_err(|e| format!("the rules could not be saved: {e}"))
}

/// The next free id: `r1`, `r2` ...
pub fn next_id(rules: &[Rule]) -> String {
    let max = rules.iter().filter_map(|r| r.id.strip_prefix('r').and_then(|n| n.parse::<u32>().ok())).max().unwrap_or(0);
    format!("r{}", max + 1)
}

/// The limits on the whole list when `rule` is added or replaces `except`.
pub fn room(rules: &[Rule], rule: &Rule, except: Option<&str>) -> Result<(), String> {
    let others: Vec<&Rule> = rules.iter().filter(|r| Some(r.id.as_str()) != except).collect();
    if others.len() >= MAX_RULES {
        return Err(format!("at most {MAX_RULES} rules"));
    }
    if others.iter().filter(|r| r.ticker == rule.ticker).count() >= MAX_PER_ASSET {
        return Err(format!("at most {MAX_PER_ASSET} rules for one asset"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
