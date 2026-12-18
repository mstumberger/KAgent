//! Worklog writes are the owner's own (time-tracker.md sections 13.2.1 and 13.2.2): the obvious ways a tool could write one are refused.
//! A shell line that runs `acli ... worklog add` or sends a write to Jira's worklog address with `curl`, `wget`, HTTPie or `xh`, and an MCP
//! tool whose name says it writes a worklog. A guard against the obvious path, not a proof: a script or another program can still call Jira.

use super::programs::programs;

/// What the shell and the MCP tools answer.
pub const REFUSED: &str = "not done: a worklog write is the owner's own: he logs on the Time view (KAgent does not write worklogs)";

const VERBS: [&str; 7] = ["add", "create", "update", "edit", "delete", "remove", "log"];

/// A tool name that writes a worklog: lower case with `_` and `-` taken out, it holds `worklog` and, outside that word, one of the verbs;
/// or it is `logwork`.
pub fn tool_writes_worklog(name: &str) -> bool {
    let n: String = name.to_ascii_lowercase().chars().filter(|c| *c != '_' && *c != '-').collect();
    if n.contains("logwork") {
        return true;
    }
    n.contains("worklog") && {
        let rest = n.replace("worklog", " ");
        VERBS.iter().any(|v| rest.contains(v))
    }
}

/// The path of a Jira worklog address: `/rest/api/<v>/issue/<key>/worklog` (any case, any host).
fn worklog_address(arg: &str) -> bool {
    let a = arg.to_ascii_lowercase();
    let Some(i) = a.find("/rest/api/") else { return false };
    let parts: Vec<&str> = a[i + "/rest/api/".len()..].split(['/', '?', '#']).collect();
    parts.len() >= 4 && parts[1] == "issue" && parts[3].starts_with("worklog")
}

fn curl_writes(args: &[String]) -> bool {
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        let method = if a == "-X" || a == "--request" {
            it.peek().map(|m| m.as_str())
        } else if let Some(m) = a.strip_prefix("--request=") {
            Some(m)
        } else if a.starts_with("-X") && a.len() > 2 && !a.starts_with("--") {
            Some(&a[2..])
        } else {
            None
        };
        if method.is_some_and(|m| !m.eq_ignore_ascii_case("GET") && !m.eq_ignore_ascii_case("HEAD")) {
            return true;
        }
        let body = ["-d", "-F", "-T", "--json", "--upload-file"].contains(&a.as_str())
            || a.starts_with("--data")
            || a.starts_with("--form")
            || (a.starts_with('-') && !a.starts_with("--") && a.len() > 2 && ['d', 'F', 'T'].contains(&a.chars().nth(1).unwrap_or(' ')));
        if body {
            return true;
        }
    }
    false
}

fn wget_writes(args: &[String]) -> bool {
    args.iter().enumerate().any(|(i, a)| {
        let method = a.strip_prefix("--method=").or_else(|| (a == "--method").then(|| args.get(i + 1).map(String::as_str)).flatten());
        method.is_some_and(|m| !m.eq_ignore_ascii_case("GET") && !m.eq_ignore_ascii_case("HEAD"))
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
        for w in ["addWorklogToJiraIssue", "updateJiraWorklog", "deleteJiraWorklog", "jira_add_worklog", "create-worklog", "editWorklog", "worklog_log", "logWork", "log_work", "removeWorklog"] {
            assert!(tool_writes_worklog(w), "{w}");
        }
        for r in ["getJiraIssueWorklogs", "jira_get_worklog", "list_worklogs", "searchJiraIssuesUsingJql", "addCommentToJiraIssue"] {
            assert!(!tool_writes_worklog(r), "{r}");
        }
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
        ] {
            assert_eq!(shell_writes_worklog(&bad), Some(REFUSED), "{bad}");
        }
        for ok in [
            format!("curl -s {url}"),
            format!("curl -X GET {url}"),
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
