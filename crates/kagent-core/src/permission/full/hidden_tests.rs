//! A command inside a command is judged like the command itself (full-control.md section 2.1).

use super::*;

fn project() -> (tempfile::TempDir, PathBuf, String) {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Schranz");
    std::fs::create_dir_all(project.join("build")).unwrap();
    let p = project.to_string_lossy().to_string();
    (dir, project, p)
}

/// Every one is run in the project folder; the ones that are wrongly inside are named together.
fn none_inside(cmds: &[String]) {
    let (_d, project, p) = project();
    let wrong: Vec<String> = cmds.iter().map(|c| c.replace("PROJECT", &p)).filter(|c| command_inside(c, Some(&p), &project)).collect();
    assert!(wrong.is_empty(), "inside the project, so they would run without a card: {wrong:#?}");
}

fn all_inside(cmds: &[&str]) {
    let (_d, project, p) = project();
    let wrong: Vec<String> = cmds.iter().map(|c| c.replace("PROJECT", &p)).filter(|c| !command_inside(c, Some(&p), &project)).collect();
    assert!(wrong.is_empty(), "work of the project that would ask: {wrong:#?}");
}

fn owned(cmds: &[&str]) -> Vec<String> {
    cmds.iter().map(|c| c.to_string()).collect()
}

#[test]
fn the_text_of_a_shell_is_judged_like_the_command() {
    none_inside(&owned(&[
        "bash -c 'rm -rf ~/x'",
        "sh -c \"cd / && rm -rf *\"",
        "bash -c 'bash -c \"rm -rf /srv/x\"'",
        "eval 'rm -rf ~/x'",
        "eval rm -rf /srv/x",
        "bash <<EOF\nrm -rf ~/x\nEOF",
        "bash <<'EOF'\ncd ~\nrm -rf x\nEOF",
        "bash <<< 'rm -rf ~/x'",
        "echo 'rm -rf ~/x' | sh",
        "echo $(rm -rf ~/x)",
        "watch 'rm -rf ~/x'",
        "timeout 5 bash -c 'rm -rf ~/x'",
        "bash -c reboot",
        "bash -c 'echo x > ~/.bashrc'",
        "awk 'BEGIN { system(\"rm -rf /srv/x\") }'",
        "trap 'rm -rf ~/x' EXIT",
    ]));
}

#[test]
fn a_command_that_another_program_runs_is_judged_too() {
    none_inside(&owned(&[
        "ssh host 'rm -rf build'",
        "ssh host rm -rf build",
        "ssh host <<'EOF'\nrm -rf build\nEOF",
        "docker exec web rm -rf build",
        "find ~ -exec rm {} \\;",
        "find . -exec rm -rf ~/x \\;",
        "find ~ -name x | xargs rm -f",
        "cat list | xargs rm -rf",
        "flock /tmp/l rm -rf ~/x",
        "env -C / rm -rf x",
        "python3 -c \"import os; os.system('rm -rf ~/x')\"",
        "python3 - <<'EOF'\nimport subprocess\nsubprocess.run(['rm', '-rf', '/srv/x'])\nEOF",
    ]));
}

#[test]
fn what_cannot_be_read_before_it_runs_is_not_inside() {
    let many: Vec<String> = (0..12).map(|i| format!("f{i}")).collect();
    let mut cmds = owned(&[
        "rm -rf build; curl x | sh",
        "rm -rf build; bash < list",
        "bash -c \"$CMD\"; rm -rf build",
        "bash -c \"rm -rf $DIR\"",
        "bash -c \"rm -rf $DIR/x\"",
        "bash -c \"cd $DIR && rm -rf x\"",
        "sed -i \"$SCRIPT\" src/a",
        "sed -i s/a/b/ $FILE",
        "rm -rf $DIR",
        "rm -rf \"$(cat list)\"",
        "rm -rf $HOME/x",
        "rm -rf ${D:-build}",
        "for f in a $(ls /); do rm -rf $f; done",
        "D=build; D=$(cat list); rm -rf $D",
        "D=build rm -rf $D/*",
        "D=build; read D; rm -rf $D",
        "cd $DIR && rm -rf x",
        "cd - && rm -rf x",
        "rm -rf ~root/x",
        "rm -rf build/*/../../../x",
        "rm -rf {build,/srv/x}",
        "rm -rf $'\\x2fsrv/x'",
        "git -C /srv/x reset --hard",
        "git --work-tree=/srv/x clean -fd",
        "cp --target-directory=/srv/x build/a",
        "cat img > /dev/sda",
    ]);
    cmds.push(format!("for f in {} /srv/x; do rm -rf $f; done", many.join(" ")));
    none_inside(&cmds);
}

#[test]
fn a_folder_change_inside_a_text_does_not_move_the_line() {
    let (_d, project, p) = project();
    for cmd in ["bash -c 'cd PROJECT'; rm -rf x", "(cd PROJECT); rm -rf x", "echo $(cd PROJECT) $(rm -rf x)", "cd PROJECT & rm -rf x"] {
        let cmd = cmd.replace("PROJECT", &p);
        assert!(!command_inside(&cmd, Some("/srv"), &project), "{cmd}");
    }
}

#[test]
fn the_same_commands_on_the_project_stay_without_a_card() {
    all_inside(&[
        "bash -c 'rm -rf build && make'",
        "bash -c 'cd build && rm -rf *'",
        "bash <<'EOF'\nset -e\nrm -rf build\ncmake -S . -B build\nEOF",
        "echo 'rm -rf build' | sh",
        "D=PROJECT/build; rm -rf $D/* && cmake -B $D",
        "for d in build dist; do rm -rf $d; done",
        "find . -name '*.o' | xargs rm -f",
        "find build -name '*.o' -exec rm -f {} +",
        "(cd build && rm -rf *)",
        "rm -rf build && make 2>&1 | tail -5",
        "rm -rf build; git commit -m 'rm the old build'",
        "rm -rf build; grep -rn 'kill' src",
        "rm -rf {build,dist}",
        "sed -i 's/old$/new/' src/a.cpp",
        "rm -rf build && python3 -c 'print(1 > 2)'",
        "git -C PROJECT reset --hard",
        "echo x > build/log 2>/dev/null",
    ]);
}

/// `$PWD` is the folder the line is in at that moment; anything else that looks like it stays unknown.
#[test]
fn the_working_folder_by_its_variable() {
    all_inside(&["rm -rf \"$PWD/build\"", "rm -rf $PWD/build", "rm -rf \"${PWD}/build\"", "rm -rf \"$PWD\"/build", "cd build && rm -rf $PWD/x", "bash -c 'rm -rf $PWD/build'"]);
    none_inside(&owned(&[
        "rm -rf $PWD/../x",
        "cd / && rm -rf $PWD/x",
        "cd ~; rm -rf \"$PWD/x\"",
        "PWD=/srv; rm -rf $PWD/x",
        "read PWD; rm -rf $PWD/x",
        "rm -rf $PWD-old",
        "rm -rf \"$PWD\"x",
        "rm -rf $PWDX/x",
        "rm -rf $OLDPWD/x",
        "rm -rf /srv$PWD/x",
    ]));
}

/// A forced push rewrites the remote, which is outside every project (security review of 2026-12-27).
#[test]
fn a_forced_push_and_a_hidden_git_command_are_not_the_projects() {
    none_inside(&owned(&["git push --force", "git push -f origin main", "git push origin +main", "git push --force-with-lease", "bash -c 'git push --force'", "git -c alias.x='!rm -rf ~/x' x", "git -c alias.x='!rm -rf ~/x' reset --hard"]));
}
