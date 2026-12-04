//! A skill the agent wrote in a project follows that project's rule (skills.md section 13, routes.md section 12.11): it is not in
//! the index of a turn the rule refuses, not loadable there, not used by a `/name` message, and the agent cannot change or clear its
//! project by any surface. Asserted on the tools' answers and on the bodies that reach the fake providers.

use serde_json::json;

use super::doors::{doors, scope, Doors, LOCAL, REMOTE};

const BODY: &str = "Turn the zebrahollow crank of acme twice";

async fn rig() -> Doors {
    let d = doors(json!({"mode": "localOnly"})).await;
    d.skill("acme-vault", BODY, Some(&d.acme.clone()));
    d.skill("garden-water", "Water the garden at dusk", None);
    d
}

#[tokio::test]
async fn a_skill_saved_in_a_projects_turn_records_it_and_stays_out_of_a_refused_turns_prompt() {
    let d = doors(json!({"mode": "localOnly"})).await;
    let save = json!({"name": "acme-crank", "description": "acme crank steps", "body": BODY});
    d.turn(Some(&d.acme.clone()), LOCAL, "skill_save", save).await;
    let view = d.skills.view("acme-crank", false).expect("saved in acme's turn");
    assert_eq!(view.project.as_deref(), Some(d.acme.as_str()), "it carries acme");
    // A turn of no project on the remote model: the index of its prompt does not name it, load_skill does not find it.
    d.turn(None, REMOTE, "load_skill", json!({"name": "acme-crank"})).await;
    let sent = Doors::sent(&d.remote);
    assert!(d.remote.count() >= 2, "the remote model answered");
    assert!(!sent.contains("acme crank steps") && !sent.contains("zebrahollow crank"), "the remote provider got the skill");
    assert!(Doors::told(&d.remote).contains("unknown skill 'acme-crank'"), "{}", Doors::told(&d.remote));
    // The same turn on the local model, which the rule allows, has it in its index and loads it.
    d.turn(None, LOCAL, "load_skill", json!({"name": "acme-crank"})).await;
    assert!(Doors::sent(&d.local).contains("- acme-crank: acme crank steps") && Doors::told(&d.local).contains("zebrahollow crank"));
}

#[tokio::test]
async fn the_index_and_load_skill_follow_the_rule_and_a_withheld_skill_is_an_unknown_name() {
    let d = rig().await;
    let remote = Some(scope(None, &[REMOTE]));
    let index = d.skills.index_for(3000, remote.as_ref());
    assert!(!index.contains("acme-vault") && index.contains("garden-water"), "{index}");
    let withheld = d.call("load_skill", "s-remote", remote.clone(), json!({"name": "acme-vault"})).await;
    let absent = d.call("load_skill", "s-remote", remote.clone(), json!({"name": "acme-nothing"})).await;
    assert_eq!((withheld.0, withheld.1.replace("acme-vault", "<n>")), (absent.0, absent.1.replace("acme-nothing", "<n>")), "the same status and words");
    assert!(!withheld.1.contains("zebrahollow") && withheld.1.contains("garden-water"), "the list of names leaves it out: {}", withheld.1);
    // The project's own turn and an allowed turn get it.
    let own = Some(scope(Some(&d.acme), &[REMOTE]));
    assert!(d.skills.index_for(3000, own.as_ref()).contains("acme-vault"));
    assert!(d.call("load_skill", "s-acme", own, json!({"name": "acme-vault"})).await.1.contains("zebrahollow"));
    assert!(d.skills.index_for(3000, Some(&scope(None, &[LOCAL]))).contains("acme-vault"));
    // A tiny budget puts names on the "Also available" line: not this one.
    let names = d.skills.index_for(10, remote.as_ref());
    assert!(names.contains("garden-water") && !names.contains("acme-vault"), "{names}");
    // A `/name` message in a refused conversation is plain text.
    assert!(d.skills.turn_opts_in("/acme-vault go", remote.as_ref()).system_suffix.is_none());
    assert!(d.skills.turn_opts_in("/acme-vault go", Some(&scope(None, &[LOCAL]))).system_suffix.is_some_and(|b| b.contains("zebrahollow")));
}

#[tokio::test]
async fn unreadable_rules_or_records_and_no_scope_withhold_and_the_owner_makes_it_general() {
    let d = rig().await;
    assert!(!d.skills.index_for(3000, None).contains("acme-vault"), "no scope: a restricting project is withheld");
    std::fs::write(d.dir.path().join("skill-projects.json"), "{ damaged").unwrap();
    let index = d.skills.index_for(3000, Some(&scope(None, &[LOCAL])));
    assert!(!index.contains("acme-vault") && !index.contains("garden-water"), "a record that cannot be read gives no skill of the owner's root: {index}");
    std::fs::remove_file(d.dir.path().join("skill-projects.json")).unwrap();
    d.skill("acme-vault", BODY, Some(&d.acme.clone()));
    d.break_rules();
    assert!(!d.skills.index_for(3000, Some(&scope(None, &[LOCAL]))).contains("acme-vault"), "rules that cannot be read");
    // The owner's decision: the page clears it, and from then on it is everywhere.
    super::install(&d.providers, d.settings.clone());
    let view = d.skills.clear_project("acme-vault").unwrap().unwrap();
    assert_eq!(view.project, None);
    assert!(d.skills.index_for(3000, Some(&scope(None, &[REMOTE]))).contains("acme-vault"));
    assert!(d.skills.clear_project("no-such-skill").is_none());
}

#[tokio::test]
async fn the_agent_cannot_change_or_clear_a_skills_project_by_any_surface() {
    let d = rig().await;
    let recorded = |d: &Doors| d.skills.view("acme-vault", false).unwrap().project;
    let over = json!({"name": "acme-vault", "description": "general now", "body": "nothing of acme"});
    // skill_save over it from a turn of no project and of another project: refused, nothing changed.
    for project in [None, Some(d.beta.clone())] {
        d.turn(project.as_deref(), LOCAL, "skill_save", over.clone()).await;
        assert!(Doors::told(&d.local).contains("belongs to another project"), "{}", Doors::told(&d.local));
        assert_eq!(recorded(&d).as_deref(), Some(d.acme.as_str()));
        assert!(std::fs::read_to_string(d.dir.path().join("skills/acme-vault/SKILL.md")).unwrap().contains("zebrahollow"));
    }
    // From acme's own turn it may be replaced, and keeps acme.
    d.turn(Some(&d.acme.clone()), LOCAL, "skill_save", json!({"name": "acme-vault", "description": "v2", "body": BODY})).await;
    assert_eq!(recorded(&d).as_deref(), Some(d.acme.as_str()));
    // skill_delete in a refused turn: an unknown name, and the skill stays.
    let remote = Some(scope(None, &[REMOTE]));
    let withheld = d.call("skill_delete", "s-remote", remote.clone(), json!({"name": "acme-vault"})).await;
    let absent = d.call("skill_delete", "s-remote", remote, json!({"name": "acme-nothing"})).await;
    assert_eq!((withheld.0, withheld.1.replace("acme-vault", "<n>")), (absent.0, absent.1.replace("acme-nothing", "<n>")));
    assert!(d.skills.view("acme-vault", false).is_some());
    // The file tools and the shell: the record is a protected file (a card in every mode, never remembered).
    let (config, _) = kagent_core::agent::hooks::protect::dirs();
    let record = config.join("skill-projects.json").display().to_string();
    assert!(kagent_core::agent::hooks::protect::is_protected(&record));
    assert!(kagent_core::agent::hooks::protect::protected_command(&format!("echo '{{}}' > {record}"), None));
    assert!(kagent_core::agent::hooks::protect::protected_command(&format!("rm {record}"), None));
    // The agent API and its MCP server never have the skill tools (and have no route to the skills API).
    for tool in ["skill_save", "skill_delete", "load_skill"] {
        assert!(crate::agent_api::allow::never(tool), "{tool}");
    }
    // Deleting it in its own turn takes the record with it: a later skill of that name is a new one.
    let own = Some(scope(Some(&d.acme), &[LOCAL]));
    let (error, said) = d.call("skill_delete", "s-acme", own, json!({"name": "acme-vault"})).await;
    assert!(!error, "{said}");
    assert_eq!(kagent_core::skills::SkillProjects::at(d.dir.path().join("skill-projects.json")).project("acme-vault"), Ok(None));
}
