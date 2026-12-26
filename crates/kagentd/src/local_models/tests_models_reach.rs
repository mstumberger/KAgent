//! Every function that hands a model path to a runtime or writes a model file goes through the models folder's guard
//! (`models-folder.md` section 3): the walk reads every production file of the daemon under `local_models/`, `speech/local/`, `ocr/` and
//! `training/` (found from the crate's root through its `mod` declarations, as `tests_reach.rs`), and in it every function with a marker.
//! Such a function calls a guard, or it is on a list below with its reason. A new call site that skips the guard fails here.

use std::path::{Path, PathBuf};

use crate::local_models::tests_reach::src::{functions, mask, production_files, strip_test, uses};

/// What hands a model path to a runtime, or writes a model file (or a folder for one). The quoted ones are read in the source with its
/// strings (environment variables), the others in code only.
const MARKERS: [&str; 9] = ["presets::write(", "Opt::Model", "Opt::Mmproj", "modelfile(", "Ready {", "dest_path(", "catalog::dests(", "hard_link(", "create_dir_all("];
const STRING_MARKERS: [&str; 4] = ["\"LITEPARSE_MODEL_DIR\"", "\"HF_HOME\"", "\"TESSDATA_PREFIX\"", "\"LLAMA_CACHE\""];

/// What proves the function asked the models folder first.
const GUARDS: [&str; 6] = [".admit(", "models_root(", "models_root_to_write(", "models_root_to_queue(", ".destination(", ".own("];

/// The folders the walk reads.
const SCOPE: [&str; 4] = ["kagentd/src/local_models/", "kagentd/src/speech/local/", "kagentd/src/ocr/", "kagentd/src/training/"];

/// Functions with a marker that need no guard of their own, each with the reason (a path that only an admitted caller gives them, or a
/// folder that is not a models folder).
const THROUGH: [(&str, &str, &str); 38] = [
    ("kagentd/src/local_models/catalog.rs", "dests", "builds the names of a set's files from checked parts; its callers ask the models folder for the root first"),
    ("kagentd/src/local_models/download.rs", "persist_downloads", "downloads.json in KAgent's data folder, not a models folder"),
    ("kagentd/src/local_models/library.rs", "hub_place", "names the one place of a Hub file under kagent/hf, to show Installed; opens nothing (no old-layout lookup: see the_old_layout_lookup_does_not_come_back)"),
    ("kagentd/src/local_models/library.rs", "save", "library.json in KAgent's data folder, not a models folder"),
    ("kagentd/src/local_models/llama_args.rs", "names", "the option table of `--help`; no path"),
    ("kagentd/src/local_models/llama_args.rs", "required", "the options a build must have; no path"),
    ("kagentd/src/local_models/llama_args.rs", "cost", "the option table; no path"),
    ("kagentd/src/local_models/llama_args.rs", "router_args", "the router's own arguments: presets.ini, not a model path"),
    ("kagentd/src/local_models/llama_args.rs", "(outside a function)", "the option enum itself"),
    ("kagentd/src/local_models/measure.rs", "store_measured", "measured.json in KAgent's data folder, not a models folder"),
    ("kagentd/src/local_models/migrate/files.rs", "hard_link", "called by link_one only, from apply_files::blocking, which passed the target through ModelsRoot::destination"),
    ("kagentd/src/local_models/migrate/files.rs", "ready_target", "called by link_one and copy_one only, from apply_files::blocking, which passed the target through ModelsRoot::destination; it never makes the models folder"),
    ("kagentd/src/local_models/migrate/files.rs", "into_place", "called by link_one and copy_one only, after ready_target"),
    ("kagentd/src/local_models/move_root/step.rs", "link_same", "called by Ctx::run only, after ModelsRoot::destination passed the destination under kagent/"),
    ("kagentd/src/local_models/move_root/step.rs", "copy", "called by Ctx::run only (directly or after link_same), after ModelsRoot::destination passed the destination under kagent/"),
    ("kagentd/src/local_models/picks.rs", "save_picks", "picks.json in KAgent's config folder"),
    ("kagentd/src/local_models/preset_ids.rs", "library_ids", "preset-ids.json in KAgent's data folder, not a models folder"),
    ("kagentd/src/local_models/presets.rs", "lines", "writes the lines of the sections `router_presets::build` made from admitted real paths"),
    ("kagentd/src/local_models/presets.rs", "write", "writes the sections `router_presets::build` made from admitted real paths"),
    ("kagentd/src/local_models/register.rs", "save_registry", "registered.json in KAgent's data folder, not a models folder"),
    ("kagentd/src/local_models/router_flight.rs", "presets_changed", "writes what build_presets built, which admits every path"),
    ("kagentd/src/local_models/router_presets.rs", "apply_probe", "drops the vision role of the rows; no path"),
    ("kagentd/src/local_models/router_proc.rs", "write_record", "router.json in KAgent's data folder, not a models folder"),
    ("kagentd/src/local_models/router_proc.rs", "new_key", "router.key in KAgent's data folder, not a models folder"),
    ("kagentd/src/local_models/runtime/install.rs", "ensure", "the llama.cpp builds: programs, kept in KAgent's data folder, not a models folder"),
    ("kagentd/src/local_models/shards.rs", "save_known", "shards.json in KAgent's data folder, not a models folder"),
    ("kagentd/src/speech/local/mod.rs", "(outside a function)", "the definition of `Ready`, not a value of it"),
    ("kagentd/src/ocr/mod.rs", "read_bytes", "a working folder for one image under <data>/ocr/tmp"),
    ("kagentd/src/ocr/pdf.rs", "read_pdf_bytes", "a working folder for one PDF under <data>/ocr/tmp"),
    ("kagentd/src/ocr/tool/pdf.rs", "with_password", "a working folder for one PDF under <data>/ocr/tmp"),
    ("kagentd/src/ocr/unlocking.rs", "unlock_pdf", "a working folder for one PDF under <data>/ocr/tmp"),
    ("kagentd/src/ocr/unpack.rs", "extract", "unpacks the OCR helper: a program, not a model"),
    ("kagentd/src/training/pyenv.rs", "run_setup", "the Python environment: a program, kept in KAgent's data folder, not a models folder"),
    ("kagentd/src/training/rust_check.rs", "check", "the validator's work folder"),
    ("kagentd/src/training/store.rs", "write_atomic", "the run's records"),
    ("kagentd/src/training/store.rs", "append", "the run's records"),
    ("kagentd/src/training/trainer.rs", "run", "the run's own checkpoints and output, before `place` moves the model"),
    ("kagentd/src/training/register.rs", "copy_then_link", "called by mv only, after ModelsRoot::destination passed the destination under kagent/"),
];

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// The functions of `src` that use a marker and no guard, with the markers they use.
fn unguarded(src: &str) -> Vec<(String, Vec<&'static str>)> {
    let code = strip_test(&mask(src));
    let mut from = 0;
    functions(&code)
        .into_iter()
        .filter_map(|(name, body)| {
            // The same bytes of the source with its strings, for the quoted markers (masking keeps every byte where it was).
            let at = code[from..].find(&body).map(|n| from + n);
            let raw = at.map(|a| &src[a..a + body.len()]).unwrap_or("");
            if let Some(a) = at {
                from = a;
            }
            let used: Vec<&str> = MARKERS.iter().copied().filter(|m| uses(&body, m)).chain(STRING_MARKERS.iter().copied().filter(|m| raw.contains(m))).collect();
            (!used.is_empty() && !GUARDS.iter().any(|g| uses(&body, g))).then_some((name, used))
        })
        .collect()
}

fn in_scope() -> Vec<(String, String)> {
    let root = crates();
    production_files(&root.join("kagentd/src/main.rs"))
        .into_iter()
        .map(|f| (f.strip_prefix(&root).unwrap().display().to_string(), f))
        .filter(|(rel, _)| SCOPE.iter().any(|s| rel.starts_with(s)))
        .map(|(rel, f)| (rel, std::fs::read_to_string(f).unwrap()))
        .collect()
}

#[test]
fn every_function_that_hands_a_model_path_goes_through_admit() {
    let files = in_scope();
    assert!(files.len() > 100, "the walk reads the four folders: {}", files.len());
    let (mut bad, mut seen) = (Vec::new(), Vec::new());
    for (rel, src) in &files {
        for (name, used) in unguarded(src) {
            let listed = THROUGH.iter().any(|(p, n, _)| p == rel && *n == name);
            if listed {
                seen.push((rel.clone(), name));
            } else {
                bad.push(format!("{rel}: {name} uses {used:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "these hand a model path to a runtime or write one without the models folder's guard: {bad:#?}");
    // An entry that no longer needs its place on a list is taken off: the lists only shrink.
    for (p, n, why) in THROUGH.iter() {
        assert!(seen.iter().any(|(sp, sn)| sp == p && sn == n), "{p}: {n} ({why}) uses no marker without a guard any more: take it off the list");
    }
}

#[test]
fn the_walk_finds_the_known_call_sites() {
    let files = in_scope();
    let guarded = |file: &str, name: &str| {
        let (_, src) = files.iter().find(|(r, _)| r == file).unwrap_or_else(|| panic!("{file} is gone"));
        functions(&strip_test(&mask(src))).into_iter().any(|(n, body)| n == name && GUARDS.iter().any(|g| uses(&body, g)))
    };
    for (file, name) in [
        ("kagentd/src/local_models/router_presets.rs", "build"),
        ("kagentd/src/local_models/router_presets.rs", "build_presets"),
        ("kagentd/src/local_models/router.rs", "start_router"),
        ("kagentd/src/local_models/library.rs", "found_scan"),
        ("kagentd/src/local_models/library.rs", "add_from_disk"),
        ("kagentd/src/local_models/register.rs", "register_ollama"),
        ("kagentd/src/local_models/download_start.rs", "start_one"),
        ("kagentd/src/local_models/download_split.rs", "start_split"),
        ("kagentd/src/local_models/download_run.rs", "transfer"),
        ("kagentd/src/local_models/shards.rs", "link_checked"),
        ("kagentd/src/local_models/migrate/apply_files.rs", "files"),
        ("kagentd/src/local_models/migrate/apply_files.rs", "blocking"),
        ("kagentd/src/speech/local/mod.rs", "ready"),
        ("kagentd/src/speech/local/store.rs", "make_choice_dir"),
        ("kagentd/src/ocr/locations.rs", "models_root"),
        ("kagentd/src/ocr/lit.rs", "program"),
        ("kagentd/src/ocr/pdf.rs", "lit_pages"),
        ("kagentd/src/ocr/tesseract.rs", "program"),
        ("kagentd/src/ocr/install.rs", "unpack_and_pull"),
        ("kagentd/src/ocr/install.rs", "install_tessdata"),
        ("kagentd/src/training/pyenv.rs", "child_env"),
        ("kagentd/src/training/register.rs", "place"),
        ("kagentd/src/training/register.rs", "mv"),
    ] {
        assert!(guarded(file, name), "{file}: {name} asks the models folder");
    }
}

/// The lookup of the layout before `kagent/` (part 4's `placed_dest`) is gone since the Move (part 8) brings such files under `kagent/`:
/// a Hub file is looked for at its one place, and nothing in the four folders builds or looks for `<root>/<author>/<repo>/<file>`.
#[test]
fn the_old_layout_lookup_does_not_come_back() {
    let files = in_scope();
    for (rel, src) in &files {
        let code = strip_test(&mask(src));
        assert!(!code.contains("placed_dest"), "{rel}: the old-layout lookup is back");
        assert!(!code.contains("old_dest_path"), "{rel}: the old layout's path is built again");
    }
    let (_, lib) = files.iter().find(|(r, _)| r == "kagentd/src/local_models/library.rs").unwrap();
    let code = strip_test(&mask(lib));
    assert_eq!(code.matches("author_repo_file(").count(), 2, "only dest_path builds <author>/<repo>/<file>, and only under kagent/hf");
    let place = functions(&code).into_iter().find(|(n, _)| n == "hub_place").map(|(_, b)| b).expect("hub_place");
    assert!(place.contains("dest_path(") && !place.contains("recorded_files") && !place.contains("author_repo_file"), "hub_place names the new place only: {place}");
}

#[test]
fn the_walk_sees_a_new_call_site_that_skips_the_guard() {
    let one = |code: &str| unguarded(code).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    assert_eq!(one("fn f(d: &Path) { std::fs::create_dir_all(d.join(\"x\")) }"), ["f"]);
    assert!(one("fn f(&self, d: &Path) { let root = self.models_root()?; root.destination(d)?; std::fs::create_dir_all(d) }").is_empty());
    assert_eq!(one("fn g(p: &Path) { let t = modelfile(p, None); }\nfn h(r: &ModelsRoot, p: &Path) { r.admit(p, Want::File)?; }"), ["g"]);
    assert_eq!(one("fn e(c: &mut Command, d: &Path) { c.env(\"HF_HOME\", d); }"), ["e"], "an environment variable is read with its string");
    assert!(one("fn s() { let x = \"create_dir_all(\"; }").is_empty(), "a marker inside a string is not a call");
    assert_eq!(one("#[cfg(test)]\nmod tests { fn t() { create_dir_all(x) } }\nfn after() { hard_link(a, b) }"), ["after"]);
}
