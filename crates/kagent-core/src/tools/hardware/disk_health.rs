//! The `disk_health` tool and the SMART summary (moved from hardware.rs).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::exec::exec;
use super::super::parse;
use super::ro_contract;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

pub struct DiskHealth {
    contract: ToolContract,
}

impl DiskHealth {
    pub fn new() -> Self {
        Self {
            contract: ro_contract(
                "disk_health",
                "SMART disk health through the root helper (asks once); without a device, lists disks.",
                json!({"type":"object","properties":{
                    "device":{"type":"string","description":"e.g. /dev/nvme0n1; omit to list disks"}
                }}),
            )
            .mutating(SideEffect::System, Risk::Low)
            .privileged()
            .timeout(60_000, 90_000),
        }
    }
}

impl Default for DiskHealth {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
struct DiskHealthArgs {
    device: Option<String>,
}

#[async_trait]
impl Tool for DiskHealth {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let device = input.get("device").and_then(Value::as_str).unwrap_or("(list)");
        // Listing is read-only; a SMART read goes through the privileged helper.
        let mut a = CallAssessment::from_contract(&self.contract, format!("smartctl {device}"), format!("smartctl {device}"));
        if input.get("device").and_then(Value::as_str).is_none_or(|d| d.is_empty()) {
            a = a.as_read_only();
        }
        a
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: DiskHealthArgs = parse(input)?;
        if args.device.as_deref().is_none_or(|d| d.is_empty()) {
            let r = exec(&ctx, &["lsblk".to_string(), "-dn".into(), "-o".into(), "NAME,TYPE,SIZE,MODEL".into()])
                .run()
                .await;
            let body = match r {
                Ok(r) => r.render(),
                Err(e) => format!("error: {e:#}"),
            };
            return Ok(ToolOutput::ok(format!("## disks\n{body}\n(pass a device such as /dev/nvme0n1 for SMART data)")));
        }
        let device = args.device.unwrap_or_default();
        let resp = super::super::privop::query_root(&ctx, &json!({"op": "smartctl", "device": device})).await?;
        if !resp.ok {
            return Ok(ToolOutput::error(format!(
                "smartctl failed ({}): {} {}",
                resp.code.unwrap_or_default(),
                resp.message.unwrap_or_default(),
                resp.stderr.trim()
            )));
        }
        let v: Value = serde_json::from_str(&resp.stdout).unwrap_or(Value::Null);
        Ok(ToolOutput::ok(summarize_smart(&device, &v)))
    }
}

/// Condense `smartctl -a -j` (ATA or NVMe) into the facts that matter.
pub fn summarize_smart(device: &str, v: &Value) -> String {
    let s = |p: &str| v.pointer(p).map(|x| x.to_string().trim_matches('"').to_string());
    let mut out = format!("## SMART {device}\n");
    for (label, ptr) in [
        ("model", "/model_name"),
        ("serial", "/serial_number"),
        ("firmware", "/firmware_version"),
        ("health passed", "/smart_status/passed"),
        ("temperature C", "/temperature/current"),
        ("power-on hours", "/power_on_time/hours"),
        ("power cycles", "/power_cycle_count"),
        ("NVMe percentage used", "/nvme_smart_health_information_log/percentage_used"),
        ("NVMe media errors", "/nvme_smart_health_information_log/media_errors"),
        ("NVMe unsafe shutdowns", "/nvme_smart_health_information_log/unsafe_shutdowns"),
        ("NVMe available spare %", "/nvme_smart_health_information_log/available_spare"),
    ] {
        if let Some(val) = s(ptr) {
            out.push_str(&format!("{label}: {val}\n"));
        }
    }
    // ATA attributes worth surfacing when non-zero.
    if let Some(table) = v.pointer("/ata_smart_attributes/table").and_then(Value::as_array) {
        for a in table {
            let name = a.get("name").and_then(Value::as_str).unwrap_or("");
            let raw = a.pointer("/raw/value").and_then(Value::as_u64).unwrap_or(0);
            let watch = ["Reallocated_Sector_Ct", "Current_Pending_Sector", "Offline_Uncorrectable", "Reported_Uncorrect", "Wear_Leveling_Count", "Media_Wearout_Indicator"];
            if watch.contains(&name) {
                out.push_str(&format!("{name}: {raw}\n"));
            }
        }
    }
    if v.is_null() {
        out.push_str("(no JSON from smartctl)\n");
    }
    out
}
