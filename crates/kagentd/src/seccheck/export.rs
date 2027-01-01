//! Export of a finding or of a target's report (security-checks.md section 20.4, rules E4, E6 and E7; security work): the stored, cleaned
//! fields, the retests and the evidence as stored. Nothing is read from the target, nothing is cut to fit, and it goes to the owner's
//! browser only.

use std::collections::HashSet;
use std::sync::TryLockError;

use serde::Serialize;
use serde_json::json;

use super::findings::Finding;
use super::report::{why_for_model, NO_PROOF_OF_SAFETY};
use super::retest::Retest;
use super::settings::{Kind, Target};
use super::store_runs::Run;
use super::zip::{self, Part};
use super::{export_text, internal, Refusal, SecCheck};
use crate::net::guard::clean;

pub const FORMAT_VERSION: u32 = 1;
pub const FINDINGS_MAX: usize = 2000;
pub const BYTES_MAX: usize = 20 * 1024 * 1024;

pub enum Of {
    Finding(String),
    Target(String),
}

pub struct Download {
    pub name: String,
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Md,
    Json,
    Csv,
    Zip,
}

impl Format {
    fn of(word: &str) -> Result<Self, Refusal> {
        match word {
            "md" => Ok(Self::Md),
            "json" => Ok(Self::Json),
            "csv" => Ok(Self::Csv),
            "zip" => Ok(Self::Zip),
            _ => Err(Refusal::new("bad_format", "the format is md, json, csv or zip")),
        }
    }

    fn ext(self) -> &'static str {
        match self {
            Self::Md => "md",
            Self::Json => "json",
            Self::Csv => "csv",
            Self::Zip => "zip",
        }
    }

    fn content_type(self) -> &'static str {
        match self {
            Self::Md => "text/markdown; charset=utf-8",
            Self::Json => "application/json",
            Self::Csv => "text/csv; charset=utf-8",
            Self::Zip => "application/zip",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Piece {
    pub sha256: String,
    pub role: String,
    pub size: i64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub check: String,
    pub severity: String,
    pub title: String,
    #[serde(rename = "where")]
    pub place: String,
    /// Words of a model, not checked (section 21.5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim: Option<String>,
    pub caveat: String,
    pub fix: String,
    pub state: String,
    pub accepted_reason: Option<String>,
    pub accepted_until: Option<i64>,
    pub first_seen: i64,
    pub last_seen: i64,
    pub ticket: Option<String>,
    pub evidence: Vec<Piece>,
    pub retests: Vec<Retest>,
    pub retests_total: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetOut {
    pub id: String,
    pub kind: &'static str,
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssetOut {
    pub kind: String,
    pub value: String,
}

/// Everything one export holds, whatever its format.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub format_version: u32,
    pub tool_version: &'static str,
    pub made_at: i64,
    pub target: TargetOut,
    /// The last run, of a target's report only.
    pub run: Option<Run>,
    pub findings: Vec<Entry>,
    pub assets: Vec<AssetOut>,
    pub other_assets: usize,
    pub not_checked: Vec<String>,
    pub notice: &'static str,
}

fn too_large(why: &str) -> Refusal {
    Refusal::new("too_large", why)
}

fn kind_word(kind: Kind) -> &'static str {
    kind.word()
}

impl SecCheck {
    /// A finding with its evidence read and checked against its hashes; `held` counts the bytes of it so far.
    fn entry(&self, f: Finding, held: &mut usize) -> Result<Entry, Refusal> {
        let mut evidence = Vec::new();
        for row in &f.evidence {
            let (_, text) = self.store.evidence(&f.id, &row.sha256)?;
            *held += text.len();
            if *held > BYTES_MAX {
                return Err(too_large("the export would be larger than 20 MiB: export single findings instead"));
            }
            evidence.push(Piece { sha256: row.sha256.clone(), role: row.role.clone(), size: row.size, text });
        }
        Ok(Entry {
            id: f.id, check: f.check, severity: f.severity, title: f.title, place: f.place, claim: f.claim, caveat: f.caveat, fix: f.fix, state: f.state,
            accepted_reason: f.accepted_reason, accepted_until: f.accepted_until, first_seen: f.first_seen, last_seen: f.last_seen,
            ticket: f.ticket, evidence, retests: f.retests, retests_total: f.retests_total,
        })
    }

    fn bundle(&self, of: &Of, with_evidence: bool) -> Result<Bundle, Refusal> {
        let (target, found, run) = match of {
            Of::Finding(id) => {
                let f = self.store.finding(id, self.now())?;
                (self.target(&f.target)?, vec![f], None)
            }
            Of::Target(id) => {
                let t = self.target(id)?;
                let found = self.store.findings(Some(&t.id), None, self.now()).map_err(internal)?;
                let run = self.store.last_run(&t.id).map_err(internal)?;
                (t, found, run)
            }
        };
        if found.len() > FINDINGS_MAX {
            return Err(too_large("more than 2000 findings: export single findings instead"));
        }
        let mut held = 0;
        let findings = found
            .into_iter()
            .map(|mut f| {
                if !with_evidence {
                    f.evidence.clear();
                }
                self.entry(f, &mut held)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let (mut assets, mut other_assets) = (Vec::new(), 0);
        if let Of::Target(_) = of {
            for a in self.store.assets(Some(&target.id)).map_err(internal)? {
                match a.in_scope {
                    true => assets.push(AssetOut { kind: a.kind, value: clean::line(&a.value, 200) }),
                    false => other_assets += 1,
                }
            }
        }
        Ok(Bundle {
            format_version: FORMAT_VERSION,
            tool_version: env!("CARGO_PKG_VERSION"),
            made_at: self.now(),
            not_checked: self.not_checked_for(&target)?,
            target: target_out(&target),
            run: run.map(cleaned),
            findings,
            assets,
            other_assets,
            notice: NO_PROOF_OF_SAFETY,
        })
    }

    /// The owner's download. Nothing is sent without its audit record, which holds ids and counts and no word of a finding.
    pub fn export(&self, of: &Of, format: &str, who: &str) -> Result<Download, Refusal> {
        let format = Format::of(format)?;
        let _one = match self.exporting.try_lock() {
            Ok(one) => one,
            // It guards no data: a panic while it was held leaves nothing half done.
            Err(TryLockError::Poisoned(one)) => one.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(Refusal::new("busy", "another export is being made: try again when it has finished")),
        };
        let bundle = self.bundle(of, format != Format::Csv)?;
        let one = matches!(of, Of::Finding(_));
        let bytes = match format {
            Format::Md => export_text::markdown(&bundle, one).into_bytes(),
            Format::Json => serde_json::to_vec_pretty(&bundle).map_err(internal)?,
            Format::Csv => export_text::csv(&bundle).into_bytes(),
            Format::Zip => archived(&bundle, one)?,
        };
        if bytes.len() > BYTES_MAX {
            return Err(too_large("the export would be larger than 20 MiB: export single findings instead"));
        }
        let mut record = json!({"phase": "export", "target": bundle.target.id, "format": format.ext(), "findings": bundle.findings.len(), "at": self.now(), "who": who});
        if let Of::Finding(id) = of {
            record["finding"] = json!(id);
        }
        self.audit(record)?;
        Ok(Download { name: file_name(&bundle.target.id, bundle.made_at, format.ext()), content_type: format.content_type(), bytes })
    }
}

/// The three files, one file per snapshot named by its hash, and the manifest (E6). The size is added up part by part, so a set that is
/// over the cap stops before the next part and the archive are built.
fn archived(b: &Bundle, one: bool) -> Result<Vec<u8>, Refusal> {
    let (mut parts, mut total) = (Vec::new(), 0);
    let mut add = |name: &str, role: &str, bytes: Vec<u8>| {
        total += bytes.len();
        if total > BYTES_MAX {
            return Err(too_large("the files of the export would be larger than 20 MiB together: export single findings instead"));
        }
        parts.push(Part { name: name.into(), role: role.into(), bytes });
        Ok(())
    };
    add("report.md", "report", export_text::markdown(b, one).into_bytes())?;
    add("findings.json", "findings", serde_json::to_vec_pretty(b).map_err(internal)?)?;
    add("findings.csv", "findings", export_text::csv(b).into_bytes())?;
    let mut seen = HashSet::new();
    for piece in b.findings.iter().flat_map(|f| &f.evidence) {
        if seen.insert(piece.sha256.as_str()) {
            add(&piece.sha256, &piece.role, piece.text.clone().into_bytes())?;
        }
    }
    zip::archive(&parts, b.made_at, b.tool_version).map_err(|why| Refusal::new("internal", format!("the archive could not be made: {why}")))
}

fn target_out(t: &Target) -> TargetOut {
    TargetOut { id: t.id.clone(), kind: kind_word(t.kind), value: clean::line(&t.value, 200), label: clean::line(&t.label, 60) }
}

/// Why and note of a run as the report writes them: one line each, and what a failed proof found stays on the page.
fn cleaned(mut run: Run) -> Run {
    for c in &mut run.checks {
        c.why = c.why.take().map(|w| why_for_model(&c.check, &w));
        c.note = c.note.take().map(|n| clean::line(&n, clean::LOG));
    }
    run
}

/// `kagent-security-<target id>-<date>.<ext>`; of the id only the characters ours are made of.
pub fn file_name(target: &str, at: i64, ext: &str) -> String {
    let id: String = target.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect();
    let date = chrono::DateTime::from_timestamp(at, 0).unwrap_or_default().format("%Y-%m-%d");
    format!("kagent-security-{id}-{date}.{ext}")
}
