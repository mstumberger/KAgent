//! The paths of `grep`, `rg` and `ag` (tools.md section 5; security review 2 of #309, decided): their first plain word is the
//! pattern, not a path, unless an option gives the pattern (`-e`, `-f`, `--regexp`, `--file`; `rg --files` and `ag -g` take none).
//! Every later plain word is a path; with none they search the working folder.

/// Options that take the next word as their value, and those of them that give the pattern.
fn valued(name: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match name {
        "rg" => (
            &["-e", "-f", "-g", "-t", "-T", "-m", "-A", "-B", "-C", "-j", "-M", "-E", "--regexp", "--file", "--glob", "--iglob", "--type", "--type-not", "--max-count", "--max-depth", "--context", "--after-context", "--before-context", "--threads", "--max-columns", "--encoding", "--type-add", "--sort", "--sortr", "--replace", "-r"],
            &["-e", "-f", "--regexp", "--file"],
        ),
        "ag" => (&["-G", "-g", "-m", "-A", "-B", "-C", "--file-search-regex", "--ignore", "--max-count", "--depth", "--context"], &["-g"]),
        _ => (&["-e", "-f", "-m", "-A", "-B", "-C", "-d", "-D", "--regexp", "--file", "--max-count", "--context", "--after-context", "--before-context", "--directories", "--devices", "--label"], &["-e", "-f", "--regexp", "--file"]),
    }
}

/// Options whose value is optional: they take the next word only when it is a number (`ag -C [LINES]`; security review 3).
fn optional_number(name: &str, option: &str) -> bool {
    name == "ag" && matches!(option, "-C" | "--context")
}

/// The paths `name` searches given `args`: `.` (the working folder) when it names none.
pub(super) fn paths(name: &str, args: &[String]) -> Vec<String> {
    let (values, patterns) = valued(name);
    let mut plain: Vec<String> = Vec::new();
    let mut pattern_given = name == "rg" && args.iter().any(|a| a == "--files");
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" {
            plain.extend(args[i + 1..].iter().cloned());
            break;
        }
        if a.starts_with("--") {
            let key = a.split('=').next().unwrap_or(a);
            pattern_given |= patterns.contains(&key);
            let next_is_value = values.contains(&a.as_str()) && (!optional_number(name, a) || args.get(i + 1).is_some_and(|v| v.chars().all(|c| c.is_ascii_digit())));
            i += if !a.contains('=') && next_is_value { 2 } else { 1 };
            continue;
        }
        if a.starts_with('-') && a.len() > 1 {
            // A cluster: its first letter that takes a value takes the rest of the word, or the next word when it is the last.
            let letters: Vec<char> = a[1..].chars().collect();
            let at = letters.iter().position(|c| values.contains(&format!("-{c}").as_str()));
            if let Some(k) = at {
                pattern_given |= patterns.contains(&format!("-{}", letters[k]).as_str());
                let optional = optional_number(name, &format!("-{}", letters[k])) && !args.get(i + 1).is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()));
                i += if k + 1 == letters.len() && !optional { 2 } else { 1 };
            } else {
                i += 1;
            }
            continue;
        }
        plain.push(a.clone());
        i += 1;
    }
    if !pattern_given && !plain.is_empty() {
        plain.remove(0);
    }
    if plain.is_empty() {
        vec![".".to_string()]
    } else {
        plain
    }
}

#[cfg(test)]
mod tests {
    use super::super::wide_search::whole_disk_in;

    #[test]
    fn the_pattern_is_not_a_path_and_shallow_listings_are_not_the_whole_disk() {
        // Every case is tried, so a failure names all the wrong ones.
        let mut wrong: Vec<&str> = Vec::new();
        for (cmd, cwd) in [
            ("grep -r / src", Some("/home/u/p")),
            ("rg / src", Some("/home/u/p")),
            ("grep -rn -e foo src", Some("/home/u/p")),
            ("find / -maxdepth 1 -name '*.conf'", None),
            ("find / -maxdepth 2 -type d", None),
            ("tree -L 2 /", None),
            ("rg .env", Some("/home/u/p")),
        ] {
            if whole_disk_in(cmd, cwd) {
                wrong.push(cmd);
            }
        }
        for (cmd, cwd) in [
            ("rg .env", Some("/")),
            ("grep -r secret", Some("/")),
            ("grep -r x /", Some("/home/u/p")),
            ("rg -e x /", Some("/home/u/p")),
            ("grep -rf patterns.txt /", Some("/home/u/p")),
            ("rg --files /", Some("/home/u/p")),
            ("find / -maxdepth 3 -name x", None),
            ("tree -L 5 /", None),
            ("find / -name x", None),
            // `ag -C` takes a number only when one follows (security review 3).
            ("ag -C secret /", Some("/home/u/p")),
            ("ag --context secret /", Some("/home/u/p")),
            ("ag -C 3 secret /", Some("/home/u/p")),
        ] {
            if !whole_disk_in(cmd, cwd) {
                wrong.push(cmd);
            }
        }
        assert!(wrong.is_empty(), "read wrong: {wrong:?}");
    }
}
