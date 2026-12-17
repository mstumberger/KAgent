//! ZCode's MCP servers (import.md section 8.1): `~/.zcode/cli/config.json` (only `mcp.servers`) and `~/.agents/mcp.json` (only
//! `mcpServers`). Shapes from ZCode's own tests, from documentation, not recorded. Nothing else of these files is read or kept. An entry
//! that starts a program is offered and added OFF. This module writes no log line and opens no connection.

use std::path::Path;

use super::mcp::{read_json, take, FileNote, Scan, MAX_USER_FILE};

const AGENT: &str = "ZCode";

pub(super) fn scan(out: &mut Scan, home: &Path) {
    let files: [(&str, &str, &str, &[&str]); 2] = [
        (".zcode/cli/config.json", "zcode:config", "ZCode (cli/config.json)", &["mcp", "servers"]),
        (".agents/mcp.json", "zcode:agents", "ZCode and other agents (.agents/mcp.json)", &["mcpServers"]),
    ];
    for (rel, prefix, place, pointer) in files {
        let path = home.join(rel);
        match read_json(&path, MAX_USER_FILE) {
            Ok(Some(doc)) => {
                let mut node = Some(&doc);
                for key in pointer {
                    node = node.and_then(|n| n.get(key));
                }
                take(out, node, prefix, place, &path, AGENT, true);
            }
            Ok(None) => {}
            Err(e) => out.files.push(FileNote { agent: AGENT, path: path.display().to_string(), entries: 0, error: Some(e) }),
        }
    }
}
