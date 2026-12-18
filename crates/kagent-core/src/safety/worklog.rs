//! Worklog writes are the owner's own (time-tracker.md sections 13.2.1 and 13.2.2): the obvious ways a tool could write one are refused.
//! A shell line that runs `acli ... worklog add` or sends a write to Jira's worklog address with `curl`, `wget`, HTTPie or `xh`, and an MCP
//! tool whose name says it writes a worklog. A guard against the obvious path, not a proof: a script or another program can still call Jira.

use super::programs::programs;

/// What the shell and the MCP tools answer.
pub const REFUSED: &str = "not done: a worklog write is the owner's own: he logs on the Time view (KAgent does not write worklogs)";

const VERBS: [&str; 7] = ["add", "create", "update", "edit", "delete", "remove", "log"];

/// What a tool name that touches worklogs holds (lower case, `_` and `-` taken out).
const TIME_WORDS: [&str; 5] = ["worklog", "logwork", "logtime", "timeentr", "timetracking"];
/// A tool that only reads starts with one of these (after a leading product word).
const READS: [&str; 5] = ["get", "list", "search", "read", "fetch"];
/// Product words a server puts before the verb (`jira_get_worklog`).
const PRODUCTS: [&str; 4] = ["jira", "atlassian", "tempo", "confluence"];

/// The words of a tool name: split at `_`, `-`, `.`, spaces and a lower-to-upper change (`getJiraIssue`), lower case.
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if matches!(c, '_' | '-' | '.' | ' ' | '/') {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        cur.extend(c.to_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A tool that only reads: its first word, or the word after a product word, is a read verb.
pub fn tool_reads(name: &str) -> bool {
    let w = words(name);
    let verb = match w.first() {
        Some(p) if PRODUCTS.contains(&p.as_str()) => w.get(1),
        first => first,
    };
    verb.is_some_and(|v| READS.contains(&v.as_str()))
}

/// A tool name that may write a worklog (time-tracker.md section 13.2.1): it touches worklogs or time entries (`worklog`, `logwork`,
/// `log_time`, `time_entry` and `time_entries`, `time_tracking`, in any case and with any separators) and it is not a read.
pub fn tool_writes_worklog(name: &str) -> bool {
    let n: String = name.to_ascii_lowercase().chars().filter(|c| !matches!(c, '_' | '-' | '.' | ' ')).collect();
    TIME_WORDS.iter().any(|t| n.contains(t)) && !tool_reads(name)
}

/// Arguments that name a worklog: a key holding `worklog`, or a text holding `/worklog`, at any depth.
fn args_touch_worklog(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Object(m) => m.iter().any(|(k, v)| k.to_ascii_lowercase().contains("worklog") || args_touch_worklog(v)),
        serde_json::Value::Array(a) => a.iter().any(args_touch_worklog),
        serde_json::Value::String(t) => t.to_ascii_lowercase().contains("/worklog"),
        _ => false,
    }
}

/// An MCP call that may write a worklog, by its name or by its arguments (a generic `jira_request` with a worklog path); a read is let
/// through. A generic request tool that hides the path (built from parts) is not seen.
pub fn call_writes_worklog(name: &str, args: &serde_json::Value) -> bool {
    tool_writes_worklog(name) || (!tool_reads(name) && args_touch_worklog(args))
}

/// The path of a Jira worklog address: `/rest/api/<v>/issue/<key>/worklog` (any case, any host).
fn worklog_address(arg: &str) -> bool {
    let a = arg.to_ascii_lowercase();
    let Some(i) = a.find("/rest/api/") else { return false };
    let parts: Vec<&str> = a[i + "/rest/api/".len()..].split(['/', '?', '#']).collect();
    parts.len() >= 4 && parts[1] == "issue" && parts[3].starts_with("worklog")
}

/// curl's short options that take a value: in a cluster (`-sXPOST`, `-sd @b.json`) the rest of the word, or else the next word, is it.
const CURL_VALUED: &str = "AbcCdDeEFHKmoPQrtTuUwxXyYz";

/// A non-GET, non-HEAD method.
fn writes_method(m: &str) -> bool {
    !m.eq_ignore_ascii_case("GET") && !m.eq_ignore_ascii_case("HEAD")
}

fn curl_writes(args: &[String]) -> bool {
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        if let Some(long) = a.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (long, None),
            };
            if name == "request" {
                let m = inline.map(String::from).or_else(|| it.peek().map(|m| m.to_string()));
                if m.is_some_and(|m| writes_method(&m)) {
                    return true;
                }
            } else if name == "json" || name == "upload-file" || name.starts_with("data") || name.starts_with("form") {
                return true;
            }
            continue;
        }
        // A cluster of short options: each character, until one that takes a value.
        let Some(cluster) = a.strip_prefix('-').filter(|c| !c.is_empty()) else { continue };
        for (i, c) in cluster.char_indices() {
            match c {
                'X' => {
                    let rest = &cluster[i + 1..];
                    let m = if rest.is_empty() { it.peek().map(|m| m.to_string()) } else { Some(rest.to_string()) };
                    if m.is_some_and(|m| writes_method(&m)) {
                        return true;
                    }
                    break;
                }
                'd' | 'F' | 'T' => return true,
                c if CURL_VALUED.contains(c) => break,
                _ => {}
            }
        }
    }
    false
}

fn wget_writes(args: &[String]) -> bool {
    args.iter().enumerate().any(|(i, a)| {
        let method = a.strip_prefix("--method=").or_else(|| (a == "--method").then(|| args.get(i + 1).map(String::as_str)).flatten());
        method.is_some_and(writes_method)
            || ["--post-data", "--post-file", "--body-data", "--body-file"].iter().any(|o| a == o || a.starts_with(&format!("{o}=")))
    })
}

fn httpie_writes(args: &[String]) -> bool {
    args.iter().any(|a| {
        ["POST", "PUT", "PATCH", "DELETE"].iter().any(|m| a.eq_ignore_ascii_case(m))
            || (!a.starts_with('-') && !a.contains("://") && !a.starts_with('/') && (a.contains(":=") || a.split_once('=').is_some_and(|(k, _)| !k.is_empty() && !k.contains('/'))))
    })
}

/// The refusal of a shell line that writes a worklog the obvious way, or none.
pub fn shell_writes_worklog(cmd: &str) -> Option<&'static str> {
    programs(cmd).iter().any(|p| {
        let low: Vec<String> = p.args.iter().map(|a| a.to_ascii_lowercase()).collect();
        match p.name.as_str() {
            "acli" => low.iter().any(|a| a.contains("worklog")) && low.iter().any(|a| VERBS[..6].contains(&a.as_str())),
            "curl" => p.args.iter().any(|a| worklog_address(a)) && curl_writes(&p.args),
            "wget" => p.args.iter().any(|a| worklog_address(a)) && wget_writes(&p.args),
            "http" | "https" | "xh" | "xhs" => p.args.iter().any(|a| worklog_address(a)) && httpie_writes(&p.args),
            _ => false,
        }
    })
    .then_some(REFUSED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_tools_that_write_a_worklog_are_known_by_their_names() {
        for w in ["addWorklogToJiraIssue", "updateJiraWorklog", "deleteJiraWorklog", "jira_add_worklog", "create-worklog", "editWorklog", "worklog_log", "logWork", "log_work", "removeWorklog",
                  // Second security review, 5: the rule is inverted, anything about worklogs or time entries that is not a read.
                  "jira_log_time", "tempo_log_time", "add_time_entry", "time_tracking_create", "jira_worklog", "LogTime", "submitTimeEntry", "jira_set_worklogs"] {
            assert!(tool_writes_worklog(w), "{w}");
        }
        for r in ["getJiraIssueWorklogs", "jira_get_worklog", "list_worklogs", "searchJiraIssuesUsingJql", "addCommentToJiraIssue", "tempo_list_time_entries", "fetchWorklog"] {
            assert!(!tool_writes_worklog(r), "{r}");
        }
        let add = serde_json::json!({"action": "add", "issue": "KA-1", "worklog": {"timeSpentSeconds": 60}});
        let path = serde_json::json!({"method": "POST", "path": "/rest/api/3/issue/KA-1/worklog", "body": {}});
        for (name, args) in [("jira_request", &path), ("jira_issue", &add), ("call_api", &serde_json::json!({"calls": [{"url": "https://x/rest/api/2/issue/KA-1/Worklog/5"}]}))] {
            assert!(call_writes_worklog(name, args), "{name} {args}");
        }
        assert!(!call_writes_worklog("getJiraIssueWorklogs", &serde_json::json!({"issueIdOrKey": "KA-1", "worklogId": "5"})), "a read with a worklog argument");
        assert!(!call_writes_worklog("addCommentToJiraIssue", &serde_json::json!({"issue": "KA-1", "body": "logged 1h"})), "no worklog in it");
    }

    #[test]
    fn the_obvious_shell_lines_that_write_a_worklog_are_refused() {
        let url = "https://x.atlassian.net/rest/api/3/issue/KA-1/worklog";
        for bad in [
            "acli jira workitem worklog add --key KA-1 --time 1h".to_string(),
            "acli jira workitem worklog delete --key KA-1 --id 5".to_string(),
            format!("curl -X POST -H 'Content-Type: application/json' -d '{{}}' {url}"),
            format!("curl --request=PUT {url}/10001"),
            format!("curl -XDELETE {url}/10001"),
            format!("curl --json '{{\"timeSpentSeconds\":60}}' {url}"),
            format!("curl -s -u me:t -d @body.json {url}"),
            format!("wget --method=DELETE {url}/1"),
            format!("wget --post-data='{{}}' {url}"),
            format!("http POST {url} timeSpentSeconds:=60"),
            format!("xh {url} comment=hi"),
            format!("sudo sh -c \"curl -X POST -d x {url}\""),
            format!("echo hi && curl -X POST -d x '{url}?notifyUsers=false'"),
            "curl -X POST -d x https://jira.local/REST/API/2/issue/KA-1/WORKLOG".to_string(),
            // Clustered short flags (second security review, 4).
            format!("curl -sd @b.json {url}"),
            format!("curl -sSd x {url}"),
            format!("curl -sXPOST {url}"),
            format!("curl -sX PUT {url}/1"),
            format!("curl -LsF a=b {url}"),
            format!("curl -sT b.json {url}"),
        ] {
            assert_eq!(shell_writes_worklog(&bad), Some(REFUSED), "{bad}");
        }
        for ok in [
            format!("curl -s {url}"),
            format!("curl -X GET {url}"),
            format!("curl -sXGET {url}"),
            format!("curl -sH 'X-d: 1' {url}"),
            format!("curl -so out.json {url}"),
            format!("wget -qO- {url}"),
            format!("http GET {url}"),
            "curl -X POST -d x https://x.atlassian.net/rest/api/3/issue/KA-1/comment".to_string(),
            "acli jira workitem worklog list --key KA-1".to_string(),
            "git log --oneline".to_string(),
        ] {
            assert_eq!(shell_writes_worklog(&ok), None, "{ok}");
        }
    }
}
