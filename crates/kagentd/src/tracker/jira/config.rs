//! `tracker.jira` and `tracker.worklog` (time-tracker.md sections 12.3 and 12.4). Inside the protected `tracker` section: the agent can
//! neither set nor read them. The credential is not here.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct JiraSection {
    /// `auto`, `mcp`, `acli` or `rest`.
    pub backend: String,
    /// `cloud` or `server` (Server and Data Center).
    pub kind: String,
    pub address: String,
    /// Cloud only: the account's email, the user of the Basic login.
    pub email: String,
    /// The name of a server of `mcp.json` that offers the Atlassian tools.
    pub mcp_server: String,
    /// The owner's tick for an address on this machine or a local network.
    pub allow_local: bool,
    /// The Time view may log, update and delete worklogs by the owner's click (time-tracker.md section 13). Off by default.
    pub logging: bool,
    /// A day whose logged total would pass this many minutes needs the owner's extra tick (60 to 1440).
    pub day_cap_min: u32,
}

impl Default for JiraSection {
    fn default() -> Self {
        Self { backend: "auto".into(), kind: "cloud".into(), address: String::new(), email: String::new(), mcp_server: String::new(), allow_local: false, logging: false, day_cap_min: 960 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct WorklogSection {
    /// Where `<Month>/DATE.json` live: absolute or `~/`; empty: not set.
    pub folder: String,
    /// The day's target in minutes (60 to 1440).
    pub target_min: u32,
    /// The slot a planned entry is rounded to (1 to 60).
    pub slot_min: u32,
    /// `HH:MM`: the review notice of a work day (time-tracker.md section 13.6); empty: none.
    pub review_at: String,
}

impl Default for WorklogSection {
    fn default() -> Self {
        Self { folder: String::new(), target_min: 480, slot_min: 15, review_at: "16:00".into() }
    }
}

impl JiraSection {
    pub fn check(&self) -> Result<(), String> {
        if !["auto", "mcp", "acli", "rest"].contains(&self.backend.as_str()) {
            return Err("jira.backend is auto, mcp, acli or rest".into());
        }
        if !["cloud", "server"].contains(&self.kind.as_str()) {
            return Err("jira.kind is cloud or server".into());
        }
        if !self.address.is_empty() {
            crate::mcp_client::remote::check_url(&self.address, self.allow_local).map_err(|e| format!("jira.address: {e}"))?;
        }
        if self.email.len() > 200 || self.email.chars().any(|c| c.is_control() || c == ':') {
            return Err("jira.email is an email address".into());
        }
        if self.mcp_server.len() > 64 || self.mcp_server.chars().any(|c| c.is_control()) {
            return Err("jira.mcpServer is the name of an MCP server".into());
        }
        if !(60..=1440).contains(&self.day_cap_min) {
            return Err(format!("jira.dayCapMin must be between 60 and 1440, not {}", self.day_cap_min));
        }
        Ok(())
    }
}

impl WorklogSection {
    pub fn check(&self) -> Result<(), String> {
        if !(60..=1440).contains(&self.target_min) {
            return Err(format!("worklog.targetMin must be between 60 and 1440, not {}", self.target_min));
        }
        if !(1..=60).contains(&self.slot_min) {
            return Err(format!("worklog.slotMin must be between 1 and 60, not {}", self.slot_min));
        }
        if !self.folder.is_empty() && !(self.folder.starts_with('/') || self.folder.starts_with("~/")) {
            return Err("worklog.folder is an absolute path or starts with ~/".into());
        }
        if !self.review_at.is_empty() && crate::tracker::settings::clock(&self.review_at).is_none() {
            return Err("worklog.reviewAt is a time like 16:00, or empty for no review notice".into());
        }
        Ok(())
    }

    /// The folder with `~` resolved; none when not set.
    pub fn path(&self) -> Option<std::path::PathBuf> {
        let f = self.folder.trim();
        if f.is_empty() {
            return None;
        }
        match f.strip_prefix("~/") {
            Some(rest) => dirs::home_dir().map(|h| h.join(rest)),
            None => Some(f.into()),
        }
    }
}
