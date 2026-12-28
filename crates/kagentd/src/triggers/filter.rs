//! Whether an event is one the trigger asks for (triggers.md section 2): a pure function of the owner's source and the checked record. The
//! reason names the filter, never a value of the event.

use kagent_core::workflow::event::Event;

use super::Source;

/// What strangers can cause as often as they like: the list of the decisions counts these (`log.rs`).
pub const FORK: &str = "from a fork";
pub const STRANGER: &str = "not from someone with write access";

pub fn matches(source: &Source, event: &Event) -> Result<(), String> {
    let need = |good: bool, why: &str| if good { Ok(()) } else { Err(why.to_string()) };
    match (source, event) {
        (Source::Run { workflows, outcomes, project }, Event::Run { workflow, outcome, project: ran_in, .. }) => {
            need(workflows.is_empty() || workflows.contains(workflow), "the run's workflow is not in the list")?;
            need(outcomes.contains(outcome), &format!("the run ended {}", outcome.word()))?;
            need(project.as_ref().is_none_or(|p| p == ran_in), "the run was in another project")
        }
        (Source::Github { repositories, events, labels, branches, ignore_bots, ignore_drafts, .. }, Event::Github { repository, event, branch, bot, draft, fork, stranger, labels: has, .. }) => {
            // First and without an option: a stranger must not start a workflow by opening a pull request (section 7).
            need(!fork, FORK)?;
            // Nor by one between two branches that are there, nor by reviewing one.
            need(!stranger, STRANGER)?;
            // GitHub's names ignore the case of ASCII letters.
            need(repositories.iter().any(|r| r.shown().eq_ignore_ascii_case(repository)), "the repository is not in the list")?;
            need(events.contains(event), &format!("{} is not asked for", event.word()))?;
            need(!(*ignore_bots && *bot), "a bot made it")?;
            need(!(*ignore_drafts && *draft), "the pull request is a draft")?;
            need(labels.is_empty() || labels.iter().any(|l| has.contains(l)), "it has none of the labels")?;
            need(branches.is_empty() || branches.iter().any(|p| like(p, branch)), "its branch matches none of the patterns")
        }
        _ => Err("another kind of event".into()),
    }
}

/// Whether `pattern` (`*` = any characters, `/` too: `kagent/*` means every branch KAgent makes) matches the whole of `name`. Linear in
/// memory and at most pattern times name steps, so no pattern can hang the poll.
fn like(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.as_bytes(), name.as_bytes());
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < n.len() {
        if i < p.len() && p[i] == b'*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && p[i] == n[j] {
            i += 1;
            j += 1;
        } else if let Some((si, sj)) = star {
            i = si + 1;
            j = sj + 1;
            star = Some((si, sj + 1));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == b'*')
}
