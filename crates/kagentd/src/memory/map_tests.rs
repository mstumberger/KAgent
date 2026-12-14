//! The memory map of the prompt (memory.md section 2): what is in it, the cap, the small-window budget, the project first.
//! Fabricated memories and tempfile stores only.

use super::*;
use crate::memory::testing::{hub, new};
use crate::memory::{MemorySection, MemoryType, NewMemory, RecallScope, SaveMode};

fn at(name: &str, r#type: MemoryType, updated: &str, description: &str) -> Memory {
    Memory::sample(name, r#type, updated, description, "body")
}

fn allow(_: &Memory) -> bool {
    true
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// A project folder with two of the known files.
fn project_folder() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("acme");
    std::fs::create_dir_all(folder.join("docs/specs")).unwrap();
    std::fs::write(folder.join("README.md"), "x").unwrap();
    let path = std::fs::canonicalize(&folder).unwrap().display().to_string();
    (dir, path)
}

#[test]
fn the_global_map_has_the_folders_and_never_the_core_files_or_a_project() {
    let (_dir, acme) = project_folder();
    let mut secret = at("acme-vault", MemoryType::Project, "2026-12-01", "the vault of acme");
    secret.project = Some(acme);
    let all = vec![
        at("user", MemoryType::User, "2026-12-01", "core"),
        at("short-answers", MemoryType::Feedback, "2026-11-20", "how the owner likes them"),
        at("router", MemoryType::Machine, "2026-11-24", "home router"),
        secret,
    ];
    let map = memory_map(&all, None, MapCaps::new(0), &allow);
    assert_eq!(
        map,
        format!("{MAP_HEADING}\n## feedback\n- short-answers: how the owner likes them (updated 2026-11-20)\n## machine\n- router: home router (updated 2026-11-24)")
    );
    assert_eq!(memory_map(&[], None, MapCaps::new(0), &allow), "", "nothing to say: no map");
}

#[test]
fn a_session_with_a_project_has_both_maps_and_never_another_projects() {
    let (_dir, acme) = project_folder();
    let (_other_dir, other) = project_folder();
    let mut build = at("build", MemoryType::Project, "2026-12-01", "how acme is built");
    build.project = Some(acme.clone());
    let mut foreign = at("zeta", MemoryType::Project, "2026-12-02", "belongs to another project");
    foreign.project = Some(other);
    let all = vec![at("router", MemoryType::Machine, "2026-11-24", "home router"), build, foreign];
    let map = memory_map(&all, Some(&acme), MapCaps::new(0), &allow);
    assert_eq!(
        map,
        format!("{MAP_HEADING}\n## machine\n- router: home router (updated 2026-11-24)\n## Project acme\nFiles in the repository: README.md, docs/specs/\n- build: how acme is built (updated 2026-12-01)")
    );
    // The project rule: a memory `allowed` refuses is not in the map.
    let none = memory_map(&all, Some(&acme), MapCaps::new(0), &|_| false);
    assert!(!none.contains("build:") && none.contains("## Project acme\nFiles in the repository"), "{none}");
    // A project with no memory and none of the known files has no map.
    let empty = tempfile::tempdir().unwrap();
    assert!(!memory_map(&all[..1], Some(empty.path().to_str().unwrap()), MapCaps::new(0), &allow).contains("Project"));
}

#[test]
fn over_the_cap_the_oldest_updated_lines_go_first_and_the_last_line_counts_them() {
    let all: Vec<Memory> = (1..=30).map(|i| at(&format!("note-{i:02}"), MemoryType::Reference, &format!("2026-11-{i:02}"), "a note about a thing the owner keeps")).collect();
    let map = fit_global(&all, 500);
    assert!(chars(&map) <= 500, "{} chars", chars(&map));
    let last = map.lines().last().unwrap();
    let kept = map.lines().filter(|l| l.starts_with("- ")).count();
    assert_eq!(last, format!("... and {} more", 30 - kept), "{map}");
    assert!(map.contains("note-30") && !map.contains("note-01"), "the newest stays, the oldest goes:\n{map}");
    // Under the cap nothing is dropped and no count line is added.
    let small = fit_global(&all[..2], 500);
    assert!(!small.contains("more") && small.contains("note-01") && small.contains("note-02"));
    // A folder with no line left loses its heading.
    let mixed = vec![at("old", MemoryType::Feedback, "2020-01-01", &"d".repeat(100)), at("new", MemoryType::Machine, "2026-12-01", &"d".repeat(100))];
    let map = fit_global(&mixed, 190);
    assert!(map.contains("## machine") && !map.contains("## feedback") && map.ends_with("... and 1 more"), "{map}");
    assert_eq!(fit_global(&all, 0), "");
}

fn fit_global(all: &[Memory], cap: usize) -> String {
    global(all, cap)
}

#[test]
fn a_long_description_is_cut_and_the_small_window_budget_holds() {
    let long = at("long", MemoryType::Reference, "2026-12-01", &"x".repeat(1000));
    let line = line(String::new(), &long);
    assert!(chars(&line.text) < 220, "{}", chars(&line.text));
    assert_eq!(MapCaps::new(8192), MapCaps { global: 600, project: 600 }, "the local model's window");
    assert_eq!(MapCaps::new(31_999), MapCaps { global: 600, project: 600 });
    assert_eq!(MapCaps::new(32_000), MapCaps { global: 1500, project: 1500 });
    assert_eq!(MapCaps::new(0), MapCaps { global: 1500, project: 1500 }, "an unknown window gets the full caps");
    // 200 memories in the global map and as many in a project's: each map within its small cap.
    let (_dir, acme) = project_folder();
    let all: Vec<Memory> = (0..200)
        .flat_map(|i| {
            let mut p = at(&format!("p-{i:03}"), MemoryType::Project, "2026-12-01", "some project fact");
            p.project = Some(acme.clone());
            [at(&format!("g-{i:03}"), MemoryType::Reference, "2026-11-01", "some global fact"), p]
        })
        .collect();
    let small = memory_map(&all, Some(&acme), MapCaps::new(8192), &allow);
    assert!(chars(&small) <= MAP_HEADING.chars().count() + 1 + 600 + 1 + 600, "{} chars", chars(&small));
    let full = memory_map(&all, Some(&acme), MapCaps::new(0), &allow);
    assert!(chars(&full) <= MAP_HEADING.chars().count() + 1 + 1500 + 1 + 1500 && chars(&full) > chars(&small), "{} chars", chars(&full));
    assert!(small.matches("... and ").count() == 2, "both maps are over their cap and say so:\n{small}");
}

#[test]
fn for_the_same_score_a_memory_of_the_sessions_project_ranks_first() {
    let (_dir, acme) = project_folder();
    let mut mine = at("acme-printer", MemoryType::Machine, "2026-11-01", "printer settings");
    mine.project = Some(acme.clone());
    let global = at("home-printer", MemoryType::Feedback, "2026-12-01", "printer settings");
    let today = chrono::NaiveDate::parse_from_str("2026-12-14", "%Y-%m-%d").unwrap();
    let names = |project: Option<&str>| recall::rank_for([&global, &mine], "printer settings", 3, today, project).into_iter().map(|h| h.memory.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(Some(&acme)), ["acme-printer", "home-printer"], "the project's first although the other is feedback and newer");
    assert_eq!(names(None), ["home-printer", "acme-printer"], "without a project nothing changes");
    // A higher score still wins over the project.
    let better = at("printer-settings", MemoryType::Machine, "2026-12-01", "printer settings printer settings");
    assert_eq!(recall::rank_for([&mine, &better], "printer settings", 3, today, Some(&acme))[0].memory.name, "printer-settings");
}

#[test]
fn the_prompt_block_carries_core_map_and_stays_the_same_from_one_message_to_the_next() {
    let (hub, _dir, _events) = hub();
    let (_pdir, acme) = project_folder();
    let save = |name: &str, r#type, desc: &str, project: Option<&str>| {
        let m = NewMemory { description: desc.into(), project: project.map(String::from), ..new(name, r#type, "the body text is not in the map") };
        hub.store().save(&m, None, SaveMode::Overwrite).unwrap();
    };
    save("short-answers", MemoryType::Feedback, "how the owner likes them", None);
    save("acme-build", MemoryType::Project, "how acme is built", Some(&acme));
    save("other-build", MemoryType::Project, "how another one is built", Some("/nonexistent/other"));
    let scope = RecallScope { project: Some(acme.clone()), refs: vec![] };
    let section = MemorySection::default();
    let (a, rule, _) = hub.prompt_split_in(&section, "something about the short answers", 0, true, Some(&scope));
    let (b, _, _) = hub.prompt_split_in(&section, "an unrelated message", 0, true, Some(&scope));
    assert_eq!(a, b, "the block does not depend on the message");
    assert!(rule && a.contains("About me:") && a.contains(MAP_HEADING), "{a}");
    assert!(a.contains("## feedback\n- short-answers: how the owner likes them"), "{a}");
    assert!(a.contains("## Project acme\nFiles in the repository: README.md, docs/specs/\n- acme-build: how acme is built"), "{a}");
    assert!(!a.contains("other-build") && !a.contains("the body text"), "another project and the bodies stay out:\n{a}");
    // Without a project in the session: the global map only. Memory off: nothing.
    let (global_only, _, _) = hub.prompt_split_in(&section, "", 0, true, Some(&RecallScope { project: None, refs: vec![] }));
    assert!(global_only.contains("short-answers") && !global_only.contains("acme-build"), "{global_only}");
    let off = MemorySection { enabled: false, ..MemorySection::default() };
    assert_eq!(hub.prompt_split_in(&off, "", 0, true, Some(&scope)).0, "");
    // The small window: core 800 + map 2 x 600 at most.
    let (small, _, _) = hub.prompt_split_in(&section, "", 8192, true, Some(&scope));
    assert!(chars(&small) < 800 + 1300 + 400, "{} chars", chars(&small));
}

/// Live voice (voice.md section 4): the map is built at every connect from the store as it is then, within the live caps, from
/// memories free of a project rule.
#[test]
fn live_voice_builds_the_map_at_every_connect_within_its_caps() {
    let (hub, _dir, _events) = hub();
    let (_pdir, acme) = project_folder();
    let save = |name: &str, desc: &str, project: Option<&str>| {
        let m = NewMemory { description: desc.into(), project: project.map(String::from), ..new(name, MemoryType::Reference, "a body") };
        hub.store().save(&m, None, SaveMode::Overwrite).unwrap();
    };
    assert_eq!(hub.live_map(None), "", "an empty store has no map");
    save("router", "home router", None);
    let first = hub.live_map(None);
    assert!(first.starts_with(MAP_HEADING) && first.contains("- router: home router"), "{first}");
    // A memory saved after that is in the map of the next connect, and a project's own lines come with the session's project.
    save("printer", "where the printer is", None);
    save("acme-build", "how acme is built", Some(&acme));
    let second = hub.live_map(Some(&acme));
    assert!(second.contains("- printer:") && second.contains("- router:"), "{second}");
    // No gate is installed here, so the live model (no scope) gets no memory of a project: "fails closed".
    assert!(!second.contains("acme-build"), "{second}");
    assert!(!hub.live_map(None).contains("acme-build"));
    // Over its caps: 400 per map.
    for i in 0..60 {
        save(&format!("fact-{i:02}"), "a fact the owner keeps for later", None);
    }
    let big = hub.live_map(None);
    assert!(chars(&big) <= MAP_HEADING.chars().count() + 1 + LIVE_GLOBAL_CHARS && big.contains("... and "), "{} chars", chars(&big));
}
