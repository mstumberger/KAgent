//! A flow's run in the archive (flows.md section 2.8): what a command printed or a worker said is in the run's record, and its secrets are not.

use kagent_core::workflow::flow::{Ask, AskKind, FlowRun, Output};

use super::*;

#[tokio::test]
async fn no_secret_of_a_node_is_in_the_archive() {
    let planted = format!("{KEY} {PASSWORD} {TOKEN}\n{PEM}");
    let mut r = rig("nothing").await;
    let def = json!({"name": "mine", "description": "d", "nodes": [{"id": "start", "kind": "start"}, {"id": "tests", "kind": "check", "argv": ["./t.sh"]}, {"id": "done", "kind": "end", "result": "ok"}], "edges": [{"from": "start", "to": "tests", "on": "ok"}, {"from": "tests", "to": "done", "on": "ok"}]});
    let now = chrono::Utc::now();
    let mut flow = FlowRun::new(serde_json::from_value(def).unwrap(), true, now);
    flow.step("ok", Output::new(true, &planted), "", "tests", now);
    let node = flow.node_mut("tests").unwrap();
    node.output = Some(Output::new(false, &format!("it printed {planted}")).with("said", planted.as_str()).with("exit_code", 1));
    node.error = planted.clone();
    node.ask = Some(Ask { kind: AskKind::Wait, text: planted.clone(), buttons: vec!["Go".into()], since: now });
    r.run.flow = Some(flow);
    let (files, _) = r.files().await;
    let record: Value = serde_json::from_str(&files["run.json"]).unwrap();
    assert!(record["flow"]["nodes"][1]["output"]["text"].as_str().unwrap().starts_with("it printed"), "the output itself is in it: {record}");
    for (name, text) in &files {
        assert!(SECRETS.iter().all(|s| !text.contains(s)), "{name} holds a secret of a node");
    }
}
