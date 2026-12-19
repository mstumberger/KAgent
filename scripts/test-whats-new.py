#!/usr/bin/env python3
"""Tests of scripts/whats-new.py, scripts/whats_new_entries.py and of the files they make (docs/specs/whats-new.md section 5).

No network, no model, no root. A throwaway git repository is made under a folder of its own; nothing of the real
checkout is changed. Run from anywhere:

    python3 scripts/test-whats-new.py
"""
import importlib.util
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SCRIPT = os.path.join(HERE, "whats-new.py")
spec = importlib.util.spec_from_file_location("whats_new", SCRIPT)
wn = importlib.util.module_from_spec(spec)
spec.loader.exec_module(wn)


def run(*cmd, cwd):
    done = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if done.returncode != 0:
        raise AssertionError(f"{cmd}: {done.stderr}")
    return done.stdout


class Repo:
    """A repository with a base commit and a branch of commits on top of it."""

    def __init__(self, subjects, todo=None, corrections=None):
        self.dir = tempfile.mkdtemp(prefix="whats-new-test-")
        g = lambda *a: run("git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", *a, cwd=self.dir)
        g("init", "-q", "-b", "main")
        g("commit", "-q", "--allow-empty", "-m", "base")
        g("tag", "base")
        for s in subjects:
            g("commit", "-q", "--allow-empty", "-m", s)
        if todo is not None:
            os.makedirs(os.path.join(self.dir, "docs"))
            pathlib.Path(self.dir, "docs/TODO.md").write_text(todo)
            g("add", "docs/TODO.md")
            g("commit", "-q", "-m", "TODO: a list")
        self.corr = os.path.join(self.dir, "corr.json")
        pathlib.Path(self.corr).write_text(json.dumps({"version": "v9.9.9", **(corrections or {})}))

    def make(self, *extra):
        """The draft from the history (--draft prints it and writes nothing); its output is kept in WN.md for the tests to read."""
        argv = ["--draft", "--repo", self.dir, "--base", "base", "--head", "HEAD", "--corrections", self.corr, *extra]
        done = subprocess.run([sys.executable, SCRIPT, *argv], capture_output=True, text=True)
        if done.returncode == 0:
            pathlib.Path(self.dir, "WN.md").write_text(done.stdout, encoding="utf-8")
        return done

    def read(self, name="WN.md"):
        return pathlib.Path(self.dir, name).read_text(encoding="utf-8")

    def close(self):
        shutil.rmtree(self.dir, ignore_errors=True)


class Generator(unittest.TestCase):
    def repo(self, *a, **k):
        r = Repo(*a, **k)
        self.addCleanup(r.close)
        return r

    def test_areas_come_in_a_fixed_order_and_lines_newest_first(self):
        r = self.repo(["Voice: the first voice thing", "Tickets: a ticket thing", "Voice: the second voice thing", "Window: a window thing"])
        self.assertEqual(r.make().returncode, 0)
        text = r.read()
        self.assertLess(text.index("## Voice"), text.index("## Tickets and the desk"))
        self.assertLess(text.index("## Tickets and the desk"), text.index("## Window and look"))
        self.assertLess(text.index("the second voice thing"), text.index("the first voice thing"), "newest first")
        self.assertIn("KAgent v9.9.9", text, "the version it speaks of")

    def test_the_prefix_decides_the_area(self):
        r = self.repo(["Telegram: a voice note", "Health: weekly check", "Network guard: a block", "Calendar: events", "Memory: a tree"])
        r.make()
        text = r.read()
        for area, line in [("Other programs", "a voice note"), ("The machine", "weekly check"), ("Network", "a block"), ("Time, calendar and markets", "events"), ("Chat and conversations", "a tree")]:
            section = text.split(f"## {area}")[1].split("\n## ")[0]
            self.assertIn(line, section, area)

    def test_what_is_about_the_repository_is_not_a_feature(self):
        r = self.repo(["Docs: a page", "Spec: a spec", "Tests: a test", "Voice: fix the test for the mic", "Voice: a real thing"])
        r.make()
        text = r.read()
        self.assertIn("a real thing", text)
        for gone in ("a page", "a spec", "a test", "the mic"):
            self.assertNotIn(gone, text)

    def test_two_drafts_give_the_same_text(self):
        r = self.repo(["Voice: a", "Tickets: b", "Window: c"])
        r.make()
        first = r.read()
        r.make()
        self.assertEqual(first, r.read())

    def test_a_draft_writes_nothing_into_the_repository(self):
        r = self.repo(["Voice: a"])
        self.assertEqual(r.make().returncode, 0)
        self.assertEqual(run("git", "status", "--porcelain", cwd=r.dir).strip().replace("?? corr.json", "").replace("?? WN.md", "").strip(), "")
        self.assertFalse(os.path.exists(os.path.join(r.dir, "docs")))

    def test_a_sentence_with_a_file_a_path_a_hash_or_a_code_is_not_written(self):
        r = self.repo(["Voice: edits docs/TODO.md", "Voice: see main.rs", "Voice: commit abcdef1234 fixed it", "Voice: stage S40 done", "Voice: call hand_off", "Voice: a plain one"])
        done = r.make()
        self.assertEqual(done.returncode, 0)
        text = r.read()
        self.assertIn("a plain one", text)
        for bad in ("TODO.md", "main.rs", "abcdef1234", "S40", "hand_off"):
            self.assertNotIn(bad, text)
        self.assertIn("5 entries need words", done.stderr)
        self.assertNotEqual(r.make("--strict").returncode, 0, "strict fails while an entry has no plain words")

    def test_words_of_the_corrections_make_such_an_entry_plain(self):
        r = self.repo(["Voice: call hand_off"], corrections={"words": {"Voice: call hand_off": "The voice can hand a job off"}})
        self.assertEqual(r.make("--strict").returncode, 0)
        self.assertIn("- The voice can hand a job off.", r.read())

    def test_skip_group_merge_and_area_do_what_they_say(self):
        r = self.repo(
            ["Voice: one", "Voice: two", "Window: three", "Window: four", "Health: five", "Health: six", "Settings: seven"],
            corrections={
                "skip": ["Voice: one"],
                "group": [{"area": "Voice", "subjects": ["Window: three", "Window: four"], "sentence": "Two window things as one"}],
                "merge": {"Health": {"lines": ["All health in one"]}},
                "area": {"Settings: seven": "Network"},
                "summary": {"Network": "A short summary."},
            },
        )
        self.assertEqual(r.make("--strict").returncode, 0)
        text = r.read()
        self.assertNotIn("Voice: one", text)
        self.assertIn("- Voice: two.", text)
        self.assertIn("- Two window things as one.", text.split("## Voice")[1].split("\n## ")[0])
        self.assertEqual(text.count("All health in one"), 1)
        self.assertNotIn("five", text)
        self.assertIn("A short summary.\n\n- Settings: seven.", text.split("## Network")[1])

    def test_a_correction_that_names_something_gone_fails(self):
        for key, value in [
            ("skip", ["Voice: not there"]),
            ("words", {"Voice: not there": "x"}),
            ("area", {"Voice: not there": "Voice"}),
            ("group", [{"area": "Voice", "subjects": ["Voice: not there"], "sentence": "x"}]),
            ("merge", {"Nowhere": {"lines": ["x"]}}),
            ("summary", {"No such area": "x"}),
            ("area", {"Voice: a": "No such area"}),
            ("nonsense", 1),
        ]:
            with self.subTest(key=key):
                r = self.repo(["Voice: a"], corrections={key: value})
                done = r.make()
                self.assertNotEqual(done.returncode, 0, done.stderr)
                self.assertTrue(done.stderr.startswith("whats-new:"), done.stderr)
                self.assertFalse(os.path.exists(os.path.join(r.dir, "WN.md")), "nothing is written")

    def test_a_correction_for_a_subject_that_is_gone_after_a_merge_of_history_fails(self):
        r = self.repo(["Voice: a"], corrections={"skip": ["Voice: a"]})
        self.assertEqual(r.make().returncode, 0)
        pathlib.Path(r.corr).write_text(json.dumps({"version": "v9.9.9", "skip": ["Voice: a"]}))
        done = subprocess.run([sys.executable, SCRIPT, "--draft", "--repo", r.dir, "--base", "HEAD", "--head", "HEAD", "--corrections", r.corr], capture_output=True, text=True)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("Voice: a", done.stderr)

    def test_a_missing_version_fails(self):
        r = self.repo(["Voice: a"])
        pathlib.Path(r.corr).write_text("{}")
        self.assertNotEqual(r.make().returncode, 0)

    def test_not_tried_for_real_yet_comes_from_the_todo(self):
        todo = (
            "- [x] A listening list of things that run.\n"
            "  Built: the pieces. Not verified: a real microphone.\n"
            "- [x] A clean list of things that run.\n"
            "  Built: the pieces, all checked.\n"
            "- [ ] Not built yet.\n"
        )
        r = self.repo([], todo=todo)
        r.make()
        text = r.read()
        self.assertIn("- A listening list of things that run (not tried for real yet).", text)
        self.assertIn("- A clean list of things that run.\n", text)
        self.assertNotIn("Not built yet", text)

    def test_the_todo_can_be_read_from_the_disk_before_it_is_committed(self):
        r = self.repo(["Voice: a"], todo="- [x] An old item.\n  Built: done.\n")
        pathlib.Path(r.dir, "docs/TODO.md").write_text("- [x] An old item.\n  Built: done.\n- [x] A new item on disk.\n  Built: done. Not verified: a real one.\n")
        self.assertEqual(r.make().returncode, 0)
        self.assertNotIn("A new item on disk", r.read(), "the head commit does not hold it yet")
        self.assertEqual(r.make("--todo-worktree").returncode, 0)
        self.assertIn("A new item on disk (not tried for real yet).", r.read())


GOOD = {
    "area": "Window and look",
    "title": "A new page",
    "text": "KAgent shows a new page in Settings.",
    "steps": ["Open Settings.", "Pick the new page."],
    "pictures": [],
    "notTried": False,
}


class Tree:
    """A throwaway git repository with entry files: a base commit, then what a test adds."""

    def __init__(self, entries=None, meta=None, pictures=(), feature_subjects=()):
        self.dir = tempfile.mkdtemp(prefix="whats-new-entries-")
        self.git = lambda *a: run("git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", *a, cwd=self.dir)
        self.git("init", "-q", "-b", "main")
        self.git("commit", "-q", "--allow-empty", "-m", "base")
        self.git("tag", "base")
        self.entries = entries if entries is not None else {"a-page": dict(GOOD)}
        self.meta = meta or {"version": "v9.9.9", "summaries": [{"area": "Window and look", "text": "A look."}], "lines": [{"area": "Voice", "text": "KAgent can talk.", "notTried": True}]}
        self.pictures = pictures

    def put(self, rel, content, binary=False):
        full = pathlib.Path(self.dir, rel)
        full.parent.mkdir(parents=True, exist_ok=True)
        full.write_bytes(content) if binary else full.write_text(content if isinstance(content, str) else json.dumps(content), encoding="utf-8")

    def write_entries(self):
        self.put("docs/whats-new/v9.9.9/version.json", self.meta)
        for fid, data in self.entries.items():
            self.put(f"docs/whats-new/v9.9.9/{fid}.json", data)
        for name, size in self.pictures:
            self.put(f"web/public/whats-new/{name}.png", b"x" * size, binary=True)

    def run(self, *args):
        return subprocess.run([sys.executable, SCRIPT, "--repo", self.dir, "--base", "base", *args], capture_output=True, text=True)

    def generate(self):
        self.write_entries()
        done = self.run()
        assert done.returncode == 0, done.stderr
        return done

    def commit(self, subject):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", subject)

    def close(self):
        shutil.rmtree(self.dir, ignore_errors=True)


class Entries(unittest.TestCase):
    def tree(self, **k):
        t = Tree(**k)
        self.addCleanup(t.close)
        return t

    def refused(self, t, needle=""):
        t.write_entries()
        done = t.run()
        self.assertNotEqual(done.returncode, 0, "the generator refuses")
        self.assertTrue(done.stderr.startswith("whats-new:"), done.stderr)
        self.assertIn(needle, done.stderr)
        self.assertFalse(os.path.exists(os.path.join(t.dir, "docs/WHATS-NEW.md")), "nothing is written")

    def test_the_three_files_are_made_from_the_entries(self):
        t = self.tree()
        t.generate()
        data = json.loads(pathlib.Path(t.dir, "docs/whats-new/list.json").read_text())
        self.assertEqual(data["installed"], "v9.9.9")
        self.assertEqual([f["id"] for f in data["versions"][0]["features"]], ["a-page"])
        self.assertEqual(list(data["versions"][0]["features"][0]), ["id", "area", "title", "text", "steps", "pictures", "notTried"])
        md = pathlib.Path(t.dir, "docs/WHATS-NEW.md").read_text()
        self.assertIn("KAgent v9.9.9", md)
        self.assertIn("- A new page: KAgent shows a new page in Settings.", md)
        self.assertIn("- KAgent can talk (not tried for real yet).", md)
        skill = pathlib.Path(t.dir, "skills/whats-new/SKILL.md").read_text()
        self.assertTrue(skill.startswith("---\nname: whats-new\ndescription: ") and skill.endswith(md))
        self.assertLess(len(skill.split("---\n")[1]), 600)

    def test_two_runs_give_the_same_bytes(self):
        t = self.tree()
        t.generate()
        names = ["docs/whats-new/list.json", "docs/WHATS-NEW.md", "skills/whats-new/SKILL.md"]
        first = [pathlib.Path(t.dir, n).read_bytes() for n in names]
        t.run()
        self.assertEqual(first, [pathlib.Path(t.dir, n).read_bytes() for n in names])

    def test_versions_are_newest_first(self):
        t = self.tree()
        t.put("docs/whats-new/v9.10.0/version.json", {"version": "v9.10.0", "summaries": [], "lines": []})
        t.write_entries()
        t.run()
        data = json.loads(pathlib.Path(t.dir, "docs/whats-new/list.json").read_text())
        self.assertEqual([v["version"] for v in data["versions"]], ["v9.10.0", "v9.9.9"])
        self.assertEqual(data["installed"], "v9.10.0")

    def test_an_invalid_entry_is_refused_each_for_its_reason(self):
        cases = [
            ("an unknown key", lambda e: e.update(extra=1), "unknown keys"),
            ("a missing key", lambda e: e.pop("steps"), "missing keys"),
            ("an unknown area", lambda e: e.update(area="Nowhere"), "area 'Nowhere'"),
            ("a file name in the text", lambda e: e.update(text="It edits main.rs now."), "main.rs"),
            ("a code word", lambda e: e.update(text="It calls hand_off now."), "hand_off"),
            ("a widget directive", lambda e: e.update(text="::widget{src=x}"), "widget directive"),
            ("a remote address", lambda e: e.update(text="See example.org over http now."), "remote address"),
            ("a tag", lambda e: e.update(text="A <b>bold</b> word."), "'<'"),
            ("an image", lambda e: e.update(text="An ![x] image."), "image"),
            ("a link", lambda e: e.update(text="A [link](/x) here."), "link"),
            ("a backtick", lambda e: e.update(text="A `code` word."), "backtick"),
            ("an em dash", lambda e: e.update(text="A dash \u2014 here."), "em dash"),
            ("a line break", lambda e: e.update(text="One.\n::widget{}"), "line break"),
            ("a hostile step", lambda e: e.update(steps=["Open <iframe src=x>."]), "step 1"),
            ("a long title", lambda e: e.update(title="x" * 61), "at most 60"),
            ("a long text", lambda e: e.update(text="word " * 61), "at most 300"),
            ("no steps", lambda e: e.update(steps=[]), "1 to 6 steps"),
            ("seven steps", lambda e: e.update(steps=["Do it."] * 7), "1 to 6 steps"),
            ("four pictures", lambda e: e.update(pictures=["a-page-1", "a-page-2", "a-page-3", "a-page-4"]), "0 to 3"),
            ("a picture of another feature", lambda e: e.update(pictures=["other-1"]), "starts with the id"),
            ("a picture name with a slash", lambda e: e.update(pictures=["a-page/../x"]), "starts with the id"),
        ]
        for name, mutate, needle in cases:
            with self.subTest(name):
                entry = json.loads(json.dumps(GOOD))
                mutate(entry)
                t = self.tree(entries={"a-page": entry})
                self.refused(t, needle)

    def test_an_id_that_is_not_a_valid_file_name_is_refused(self):
        for bad in ("Bad_Id", "version2" + "x" * 50):
            with self.subTest(bad):
                self.refused(self.tree(entries={bad: dict(GOOD)}), "not a valid id")

    def test_a_hostile_line_or_summary_is_refused(self):
        for key, value in (("lines", [{"area": "Voice", "text": "Open http://evil.example now.", "notTried": False}]), ("summaries", [{"area": "Voice", "text": "::widget{}"}]), ("lines", [{"area": "Voice", "text": "No full stop", "notTried": False}])):
            with self.subTest(key=key):
                meta = {"version": "v9.9.9", "summaries": [], "lines": [], key: value}
                self.refused(self.tree(meta=meta))

    def test_the_folder_name_and_the_version_must_agree(self):
        t = self.tree(meta={"version": "v1.2.3", "summaries": [], "lines": []})
        self.refused(t, "not the folder name")

    def test_pictures_must_exist_be_named_and_fit_the_budget(self):
        entry = {**GOOD, "pictures": ["a-page-1"]}
        self.refused(self.tree(entries={"a-page": entry}), "missing")
        self.refused(self.tree(entries={"a-page": dict(GOOD)}, pictures=[("a-page-1", 10)]), "no entry names")
        self.refused(self.tree(entries={"a-page": entry}, pictures=[("a-page-1", 110 * 1024 + 1)]), "over budget")
        self.refused(self.tree(entries={"a-page": entry}, pictures=[("a-page-1", 10), ("Bad Name", 10)]), "not a picture of the set")
        t = self.tree(entries={"a-page": entry}, pictures=[("a-page-1", 10)])
        t.generate()
        self.assertEqual(t.run("--check").returncode, 0)
        self.assertEqual(json.loads(pathlib.Path(t.dir, "docs/whats-new/list.json").read_text())["versions"][0]["features"][0]["pictures"], ["a-page-1"])

    def test_check_fails_on_a_stale_file_and_prints_the_command(self):
        t = self.tree()
        t.generate()
        self.assertEqual(t.run("--check").returncode, 0)
        for name in ("docs/whats-new/list.json", "docs/WHATS-NEW.md", "skills/whats-new/SKILL.md"):
            with self.subTest(name):
                full = pathlib.Path(t.dir, name)
                good = full.read_text()
                full.write_text(good + "edited by hand\n")
                done = t.run("--check")
                self.assertNotEqual(done.returncode, 0)
                self.assertIn("run python3 scripts/whats-new.py and commit", done.stderr)
                self.assertIn(name, done.stderr)
                full.write_text(good)
        pathlib.Path(t.dir, "docs/WHATS-NEW.md").unlink()
        self.assertNotEqual(t.run("--check").returncode, 0, "a missing file is stale too")

    def test_check_on_a_tree_without_the_folder_passes_and_says_so(self):
        t = self.tree()
        done = t.run("--check")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("nothing to check", done.stdout)

    def test_the_branch_rule(self):
        t = self.tree()
        t.generate()
        t.commit("Docs: entries")  # the entries are in base for the cases below
        t.git("tag", "-f", "base")
        # a feature subject without an entry fails and names the subject
        t.git("commit", "-q", "--allow-empty", "-m", "Voice: a new thing")
        done = t.run("--check")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("Voice: a new thing", done.stderr)
        self.assertIn("docs/whats-new/", done.stderr)
        # with an entry (an untracked one counts) it passes
        t.put("docs/whats-new/v9.9.9/second.json", {**GOOD, "title": "A second page"})
        self.assertEqual(t.run().returncode, 0)
        self.assertEqual(t.run("--check").returncode, 0)
        # only documents, tests and fixes: no entry needed
        t2 = self.tree()
        t2.generate()
        t2.commit("Docs: entries")
        t2.git("tag", "-f", "base")
        for s in ("Docs: a page", "Spec: a spec", "Tests: more", "Voice: fix the test for the mic", "Voice: fix a crash"):
            t2.git("commit", "-q", "--allow-empty", "-m", s)
        self.assertEqual(t2.run("--check").returncode, 0, t2.run("--check").stderr)
        # a subject without a prefix is not a feature line either way; a base equal to HEAD has nothing to look at
        t2.git("commit", "-q", "--allow-empty", "-m", "Voice: a real feature")
        self.assertNotEqual(t2.run("--check").returncode, 0)
        done = subprocess.run([sys.executable, SCRIPT, "--repo", t2.dir, "--base", "HEAD", "--check"], capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_the_branch_rule_does_not_apply_to_a_tree_without_the_folder(self):
        t = self.tree()
        t.git("commit", "-q", "--allow-empty", "-m", "Voice: a feature on a branch below")
        done = t.run("--check")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("nothing to check", done.stdout)

    def test_the_generator_has_a_no_network_or_history_input(self):
        t = self.tree()
        t.generate()
        first = pathlib.Path(t.dir, "docs/WHATS-NEW.md").read_text()
        t.git("commit", "-q", "--allow-empty", "-m", "Voice: history changes nothing")
        t.run()
        self.assertEqual(first, pathlib.Path(t.dir, "docs/WHATS-NEW.md").read_text())



class Shipped(unittest.TestCase):
    """The files of this checkout."""

    def read(self, path):
        return pathlib.Path(ROOT, path).read_text(encoding="utf-8")

    def test_the_shipped_skill_holds_the_text_of_the_list(self):
        skill = self.read("skills/whats-new/SKILL.md")
        self.assertTrue(skill.endswith(self.read("docs/WHATS-NEW.md")))
        self.assertTrue(skill.startswith("---\nname: whats-new\n"))
        description = skill.split("\n")[2]
        self.assertLess(len(description), 700, "its line in the skills index")
        version = json.loads(self.read("docs/whats-new/v0.0.3/version.json"))["version"]
        self.assertIn(version, description)

    def test_the_migrated_list_keeps_every_line_of_the_first_list(self):
        old = [l for l in self.read("scripts/whats-new-first-list.md").splitlines() if l.startswith("- ")]
        now = self.read("docs/WHATS-NEW.md").splitlines()
        self.assertEqual(len(old), 82)
        for line in old:
            self.assertIn(line, now)

    def test_the_committed_files_are_what_the_entries_make(self):
        import whats_new_entries as e
        made, _ = e.files(ROOT)
        for path, content in made.items():
            self.assertEqual(self.read(path), content, f"{path}: {e.RUN}")

    def test_no_sentence_of_the_list_holds_a_file_a_hash_or_a_code(self):
        for line in self.read("docs/WHATS-NEW.md").splitlines():
            if line.startswith("- "):
                self.assertEqual(wn.offenders(line), [], line)
                self.assertNotIn("`", line)
                self.assertNotIn("\u2014", line)

    def test_every_area_has_a_summary_and_lines(self):
        text = self.read("docs/WHATS-NEW.md")
        for area in wn.ORDER:
            if f"## {area}\n" in text:
                section = text.split(f"## {area}\n")[1].split("\n## ")[0].strip("\n").split("\n")
                self.assertFalse(section[0].startswith("- "), f"{area} starts with its summary")
                self.assertTrue(any(l.startswith("- ") for l in section), area)

    def test_every_link_and_image_of_the_pages_exists(self):
        for page in ("docs/GUIDE.md", "docs/WHATS-NEW.md", "README.md"):
            path = os.path.join(ROOT, page)
            self.assertTrue(os.path.exists(path), f"{page} is missing")
            text = self.read(page)
            for target in re.findall(r"!?\[[^\]]*\]\(([^)\s]+)\)", text):
                if re.match(r"[a-z]+:", target) or target.startswith("#"):
                    continue
                file = os.path.normpath(os.path.join(os.path.dirname(path), target.split("#")[0]))
                self.assertTrue(os.path.exists(file), f"{page}: {target}")


class Guide(unittest.TestCase):
    def test_the_guide_is_linked_from_the_readme_and_the_about_page_and_uses_screenshots_that_exist(self):
        guide = pathlib.Path(ROOT, "docs/GUIDE.md").read_text(encoding="utf-8")
        self.assertIn("(docs/GUIDE.md)", pathlib.Path(ROOT, "README.md").read_text(encoding="utf-8"))
        self.assertIn("docs/GUIDE.md", pathlib.Path(ROOT, "web/src/settings/sections/About.tsx").read_text(encoding="utf-8"))
        images = re.findall(r"!\[[^\]]*\]\((images/[^)]+)\)", guide)
        self.assertGreaterEqual(len(images), 8)
        for name in ("tickets-plan.png", "runs.png", "settings-voice.png", "settings-coders.png", "settings-ticket-plans.png"):
            self.assertIn(f"images/{name}", images, "a page without a screenshot of its own got one")
        self.assertNotIn("\u2014", guide)
        self.assertIn("WHATS-NEW.md", guide)


if __name__ == "__main__":
    unittest.main(verbosity=1)
