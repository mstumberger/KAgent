//! The check right before a resume starts (coders.md section 7.3): the conversation is not in use, has not changed since the owner
//! approved it, and its folder is the same folder (device and inode) the run goes to. It also says whether the run continues a copy.

use std::path::Path;
use std::sync::Arc;

use kagent_core::agent::children::history::{Resume, SessionState, CHANGED, IN_USE};
use kagent_core::agent::children::CoderTool;
use kagent_core::tools::coder_sessions::continues_copy;

use super::Coders;

/// `Ok(fork)`: the start may go on, and continues a copy when `fork`; `Err`: why not, in a plain sentence.
pub async fn recheck(coders: &Arc<Coders>, tool: CoderTool, resume: &Resume, folder: &Path) -> Result<bool, String> {
    let me = coders.clone();
    let history = tokio::task::spawn_blocking(move || me.history(Some(tool), &[])).await.map_err(|e| format!("the index failed: {e}"))?;
    let id = resume.id.as_str();
    let session = history.sessions.into_iter().find(|s| s.id == id).ok_or_else(|| format!("no conversation '{id}' of {} on this machine", tool.label()))?;
    match session.state {
        SessionState::InUse => return Err(IN_USE.into()),
        SessionState::FolderGone => return Err(format!("its folder is gone: {}", kagent_core::safety::shown(session.folder.as_deref().unwrap_or("?"), false))),
        SessionState::Running | SessionState::Idle => {}
    }
    if let Some(why) = session.refusal.clone() {
        return Err(why);
    }
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if session.folder.as_deref().is_none_or(|f| canon(Path::new(f)) != canon(folder)) {
        return Err(format!("a resume works in the folder of its conversation: {}", kagent_core::safety::shown(session.folder.as_deref().unwrap_or("folder unknown"), false)));
    }
    if let (Some(then), Some(now)) = (resume.stamp, session.stamp) {
        if then != now {
            return Err(CHANGED.into());
        }
    }
    // The folder the process gets is the one approved (a folder swapped for another under the same name is refused).
    use std::os::unix::fs::MetadataExt;
    let here = std::fs::metadata(folder).ok().map(|m| (m.dev(), m.ino()));
    if session.stamp.and_then(|s| s.folder) != here || here.is_none() {
        return Err(CHANGED.into());
    }
    Ok(continues_copy(&session))
}
