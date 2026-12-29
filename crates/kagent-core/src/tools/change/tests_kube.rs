//! The file tools never write a kubeconfig (kubernetes.md section 8): a changed one points a listed cluster at another server.

use super::*;
use crate::agent::hooks::protect::kube;
use crate::permission::{Decision, PermissionEngine, PermissionMode};

fn inputs(path: &str) -> [(Box<dyn Tool>, Value); 4] {
    [
        (Box::new(WriteFile::new()), json!({"path": path, "content": "x"})),
        (Box::new(Write::new()), json!({"path": path, "content": "x"})),
        (Box::new(Write::new()), json!({"file_path": path, "content": "x"})),
        (Box::new(EditFile::new()), json!({"path": path, "old": "server", "new": "x"})),
    ]
}

#[tokio::test]
async fn a_kubeconfig_is_written_by_no_file_tool() {
    let d = tempfile::tempdir_in(home()).unwrap();
    let listed = d.path().join("lab.yaml");
    let link = d.path().join("link.yaml");
    std::fs::write(&listed, "server: https://127.0.0.1:6443").unwrap();
    std::os::unix::fs::symlink(&listed, &link).unwrap();
    // `deep` leads out of its own folder: `deep/../lab.yaml` is the listed file only once the link is followed.
    std::fs::create_dir_all(d.path().join("a")).unwrap();
    std::fs::create_dir_all(d.path().join("b")).unwrap();
    std::os::unix::fs::symlink(d.path().join("b"), d.path().join("a/deep")).unwrap();
    kube::follow(vec![listed.clone()]);
    let shown = |p: &Path| p.display().to_string();
    let engine = PermissionEngine::new(PermissionMode::Full, vec![]);
    for path in [shown(&listed), shown(&link), "~/.kube/config".into(), "~/.kube/new/file".into(), "/etc/rancher/k3s/k3s.yaml".into()] {
        for (tool, input) in inputs(&path) {
            let a = tool.assess(&input);
            assert!(a.refuse.as_deref().is_some_and(|w| w.contains("kubeconfig")), "{path}: {a:?}");
            assert!(matches!(engine.evaluate("s", "write", &a), Decision::Deny { .. }), "{path}");
        }
    }
    // Refused when it runs too, whatever the assessment said.
    for path in [shown(&listed), shown(&link), shown(&d.path().join("a/deep/../lab.yaml"))] {
        for (tool, input) in inputs(&path) {
            let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 24_000);
            let out = tool.call(input, ctx).await.map_or_else(|e| e.to_string(), |o| o.content);
            assert!(out.contains("kubeconfig") && out.contains("refused"), "{path}: {out}");
        }
    }
    assert_eq!(std::fs::read_to_string(&listed).unwrap(), "server: https://127.0.0.1:6443");
    let other = shown(&d.path().join("notes.yaml"));
    assert!(inputs(&other).iter().all(|(t, i)| t.assess(i).refuse.is_none()), "another file is written as before");
    kube::follow(Vec::new());
}
