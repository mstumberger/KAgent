use super::*;

fn at_time(day: u32, hour: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 11, day).unwrap().and_hms_opt(hour, 0, 0).unwrap()
}

#[tokio::test]
async fn only_inside_the_work_hours_unless_the_owner_started_it_by_hand() {
    let mut r = Rig::new();
    // Saturday 10:00, Monday 07:00 and Monday 17:00 are outside 08:00 to 16:30 on weekdays.
    for local in [at_time(28, 10), at_time(30, 7), at_time(30, 17)] {
        r.local = local;
        assert_eq!(r.tick(5, at("code", "main.rs")).await, State::OutsideHours, "{local}");
    }
    assert!(r.fake.reads.lock().unwrap().is_empty(), "nothing is read outside the hours, not even the lock");
    assert!(r.all().is_empty());
    // By hand: recorded until the hand start ends.
    r.engine.start_by_hand(r.now + 3600);
    assert_eq!(r.tick(5, at("code", "main.rs")).await, State::Recording);
    assert_eq!(r.all().len(), 1);
    r.now += 4000;
    assert_eq!(r.tick(5, at("code", "main.rs")).await, State::OutsideHours, "the hand start is over");
    // Inside the hours it is recorded without a hand start.
    r.local = at_time(30, 8);
    assert_eq!(r.tick(5, at("code", "main.rs")).await, State::Recording);
    r.local = at_time(30, 16);
    assert_eq!(r.tick(5, at("code", "main.rs")).await, State::Recording, "16:00 is inside, 16:30 is the end");
}

#[tokio::test]
async fn an_excluded_application_is_never_stored_by_title() {
    let mut r = Rig::new();
    r.tick(5, at("org.keepassxc.KeePassXC", "Passwords - KeePassXC")).await;
    r.tick(5, at("org.keepassxc.KeePassXC", "Bank - KeePassXC")).await;
    r.tick(5, at("brave-browser", "Mail - Brave (Private)")).await;
    r.tick(5, at("firefox", "Wikipedia \u{2014} Mozilla Firefox Private Browsing")).await;
    r.tick(5, at("brave-browser", "Online banking - Moja banka")).await;
    r.tick(5, at("brave-browser", "Lab results - Patient portal")).await;
    r.tick(5, at("code", "notes.md - KAgent - Visual Studio Code")).await;
    let a = r.all();
    assert_eq!(a.len(), 2, "all the excluded samples are one stretch, then the work: {a:?}");
    for x in &a[..a.len() - 1] {
        assert_eq!(x.kind, Kind::Excluded, "{x:?}");
        assert!(x.title.is_empty() && x.app.is_empty() && x.project.is_empty() && x.folder.is_empty() && x.branch.is_empty(), "nothing but the kind and the time is stored: {x:?}");
    }
    assert_eq!(a.last().unwrap().kind, Kind::Work);
    let dump = format!("{a:?}");
    for secret in ["KeePassXC", "Passwords", "Moja banka", "Patient", "Wikipedia"] {
        assert!(!dump.contains(secret), "{secret} reached the store: {dump}");
    }
    // The owner's own lists replace the shipped ones.
    r.cfg.exclude_titles = vec!["standup".into()];
    r.cfg.exclude_apps = vec![];
    r.tick(5, at("slack", "Daily standup - Slack")).await;
    r.tick(5, at("org.keepassxc.KeePassXC", "KeePassXC")).await;
    let a = r.all();
    assert_eq!(a[a.len() - 2].kind, Kind::Excluded);
    assert_eq!(a[a.len() - 1].kind, Kind::Work, "the list is the owner's now");
}

#[tokio::test]
async fn outside_a_work_folder_no_title_is_stored() {
    let d = tempfile::tempdir().unwrap();
    let work = d.path().join("CyberGrid");
    std::fs::create_dir_all(work.join("kagent")).unwrap();
    std::fs::create_dir_all(d.path().join("hobby/game")).unwrap();
    let mut r = Rig::new();
    r.cfg.work_folders = vec![work.display().to_string()];
    // An IDE on a project under the work folder is work, with its project and folder.
    r.tick(5, at("jetbrains-idea", "kagent \u{2013} main.rs")).await;
    r.tick(5, at("jetbrains-idea", "kagent \u{2013} lib.rs")).await;
    // The same IDE on a project that is not under it, and a browser, are outside work.
    r.tick(5, at("jetbrains-idea", "game \u{2013} secret-level.rs")).await;
    r.tick(5, at("brave-browser", "Football results - Brave")).await;
    let a = r.all();
    assert_eq!((a[0].kind, a[0].project.as_str(), a[0].folder.as_str()), (Kind::Work, "kagent", work.join("kagent").to_str().unwrap()), "{a:?}");
    assert_eq!(a[1].kind, Kind::Work);
    for x in &a[2..] {
        assert_eq!(x.kind, Kind::Outside, "{x:?}");
        assert!(x.title.is_empty() && x.app.is_empty() && x.project.is_empty() && x.folder.is_empty(), "{x:?}");
    }
    assert!(!format!("{a:?}").contains("secret-level") && !format!("{a:?}").contains("Football"));
    // An application on the include list is work wherever its window is.
    r.cfg.include_apps = vec!["slack".into()];
    r.tick(5, at("Slack", "huddle - Slack")).await;
    assert_eq!(r.all().last().unwrap().kind, Kind::Work);
    // With neither set, everything inside the hours is work.
    let mut open = Rig::new();
    open.tick(5, at("brave-browser", "Docs - Brave")).await;
    assert_eq!(open.all()[0].kind, Kind::Work);
}

#[tokio::test]
async fn a_terminal_is_work_by_the_folder_of_its_foreground_program() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("CyberGrid/kagent");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/KA-31-time-tracker\n").unwrap();
    let proc = d.path().join("proc");
    let dir = |pid: u32| {
        let p = proc.join(pid.to_string());
        std::fs::create_dir_all(p.join("task").join(pid.to_string())).unwrap();
        p
    };
    let (term, shell) = (dir(100), dir(101));
    std::fs::write(term.join("task/100/children"), "101").unwrap();
    std::fs::write(term.join("stat"), "100 (konsole) S 1 100 100 0 -1 0\n").unwrap();
    std::fs::write(shell.join("task/101/children"), "").unwrap();
    std::fs::write(shell.join("stat"), "101 (fish) S 100 101 101 34816 101 0\n").unwrap();
    std::os::unix::fs::symlink(&repo, shell.join("cwd")).unwrap();
    let mut r = Rig::new();
    r.engine.proc_root = proc;
    r.cfg.work_folders = vec![d.path().join("CyberGrid").display().to_string()];
    let konsole = Scene { window: Ok(Some(Focused { class: "konsole".into(), title: "fish - Konsole".into(), pid: 100 })), ..at("", "") };
    r.tick(5, konsole).await;
    let a = r.all();
    assert_eq!((a[0].kind, a[0].project.as_str(), a[0].branch.as_str()), (Kind::Work, "kagent", "KA-31-time-tracker"), "{a:?}");
    assert_eq!(a[0].folder, repo.display().to_string());
}

#[tokio::test]
async fn forget_removes_exactly_the_last_minutes() {
    let mut r = Rig::new();
    // Three activities: one from 100 minutes ago to 50 minutes ago, one 50 to 8 minutes ago, one running.
    let mk = |start: i64, end: i64, title: &str| Activity { id: 0, start, end, kind: Kind::Work, app: "code".into(), title: title.into(), project: String::new(), folder: String::new(), branch: String::new(), url: String::new() };
    let now = r.now;
    r.store.insert(&mk(now - 6000, now - 3000, "old")).unwrap();
    r.store.insert(&mk(now - 3000, now - 480, "middle")).unwrap();
    r.store.insert(&mk(now - 480, now, "recent")).unwrap();
    let (deleted, cut) = r.engine.forget(now, 10).unwrap();
    assert_eq!((deleted, cut), (1, 1), "the recent one is gone, the middle one is cut to the window's start");
    let a = r.all();
    assert_eq!(a.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), ["old", "middle"]);
    assert_eq!(a[1].end, now - 600, "the part before the window stays");
    assert_eq!(a[0].end, now - 3000, "older ones are untouched");
}

#[tokio::test]
async fn forget_lets_go_of_the_running_activity() {
    let mut r = Rig::new();
    r.tick(5, at("code", "a")).await;
    r.tick(5, at("code", "a")).await;
    r.engine.forget(r.now, 5).unwrap();
    assert!(r.all().is_empty());
    r.tick(5, at("code", "a")).await;
    assert_eq!(r.all().len(), 1, "a new activity starts: the one that was forgotten is not brought back");
}

#[tokio::test]
async fn retention_deletes_old_rows() {
    let mut r = Rig::new();
    r.now = 1_000 * 86_400;
    let mk = |start: i64, end: i64| Activity { id: 0, start, end, kind: Kind::Work, app: "code".into(), title: "t".into(), project: String::new(), folder: String::new(), branch: String::new(), url: String::new() };
    let day = 86_400;
    r.store.insert(&mk(r.now - 100 * day, r.now - 100 * day + 600)).unwrap();
    r.store.insert(&mk(r.now - 89 * day, r.now - 89 * day + 600)).unwrap();
    r.cfg.keep_days = 90;
    r.tick(5, at("code", "main.rs")).await;
    let a = r.all();
    assert_eq!(a.len(), 2, "the 100 day old one is gone, the 89 day old one and the new one stay: {a:?}");
    assert!(a.iter().all(|x| x.start > r.now - 90 * day));
    // keepDays 0 keeps everything; it runs once a day.
    let mut keep = Rig::new();
    keep.now = 1_000 * day;
    keep.cfg.keep_days = 0;
    keep.store.insert(&mk(keep.now - 900 * day, keep.now - 900 * day + 60)).unwrap();
    keep.tick(5, at("code", "x")).await;
    assert_eq!(keep.all().len(), 2);
    // It also runs while the tracker is off: old rows do not wait for it to be switched on.
    let mut off = Rig::new();
    off.now = 1_000 * day;
    off.cfg = TrackerSection::default();
    off.store.insert(&mk(off.now - 200 * day, off.now - 200 * day + 60)).unwrap();
    off.tick(5, at("code", "x")).await;
    assert!(off.all().is_empty());
}

#[tokio::test]
async fn the_url_column_stays_empty() {
    let mut r = Rig::new();
    r.tick(5, at("brave-browser", "https://secret.example/path?token=1 - Brave")).await;
    assert!(r.all().iter().all(|a| a.url.is_empty()), "browser tab URLs are not read in this item");
}

#[tokio::test]
async fn delete_everything_needs_a_confirmation_and_one_activity_goes_alone() {
    let mut r = Rig::new();
    r.tick(5, at("code", "a")).await;
    r.tick(5, at("brave", "b")).await;
    let t = Tracker::new(r.store.clone(), Arc::new(std::sync::RwLock::new(crate::settings::Settings::defaults())), tokio::sync::broadcast::channel(8).0, Arc::new(Fake::default()), Arc::new(|t: &str| t.to_string()), Arc::new(FakeEnv::default()));
    assert!(t.delete_all(false).await.is_err());
    assert_eq!(r.all().len(), 2, "nothing went without the confirmation");
    let first = r.all()[0].id;
    assert!(t.delete(first).await.unwrap());
    assert!(!t.delete(first).await.unwrap(), "already gone");
    assert_eq!(r.all().len(), 1);
    assert_eq!(t.delete_all(true).await.unwrap()["deleted"], 1);
    assert!(r.all().is_empty());
    assert!(t.forget(4).await.is_err() && t.forget(241).await.is_err(), "5 to 240 minutes");
}

/// P15: nothing leaves the machine. The tracker's code has no way to reach the network: no HTTP client, no socket, no mail.
#[test]
fn no_network_in_the_tracker() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "tests" && n != "jira") {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("tests.rs") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tracker"), &mut files);
    assert!(files.len() >= 8, "the module was found: {files:?}");
    // `jira/` is the one place with network code (K4): the Jira client, checked by its own tests (the address, the redirects, the credential).
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for word in ["reqwest", "TcpStream", "UdpSocket", "hyper::", "TelegramSink", "Notifier::set_telegram", "curl", "wget"] {
            assert!(!text.contains(word), "{} mentions {word}", f.display());
        }
    }
}
