#!/usr/bin/env python3
"""Tests of scripts/whats-new.py and of the files it makes (docs/specs/whats-new.md section 5).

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
        argv = ["--repo", self.dir, "--base", "base", "--head", "HEAD", "--corrections", self.corr, "--out", "WN.md", "--skill", "SKILL.md", *extra]
        done = subprocess.run([sys.executable, SCRIPT, *argv], capture_output=True, text=True)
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

    def test_two_runs_give_the_same_files(self):
        r = self.repo(["Voice: a", "Tickets: b", "Window: c"])
        r.make()
        first = (r.read(), r.read("SKILL.md"))
        r.make()
        self.assertEqual(first, (r.read(), r.read("SKILL.md")))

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
        done = subprocess.run([sys.executable, SCRIPT, "--repo", r.dir, "--base", "HEAD", "--head", "HEAD", "--corrections", r.corr, "--out", "WN.md", "--skill", ""], capture_output=True, text=True)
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

    def test_the_skill_holds_the_text_of_the_file_and_names_its_triggers(self):
        r = self.repo(["Voice: a", "Window: b"], corrections={"summary": {"Voice": "S."}})
        r.make()
        skill = r.read("SKILL.md")
        self.assertTrue(skill.startswith("---\nname: whats-new\ndescription: "))
        self.assertTrue(skill.endswith(r.read()))
        head = skill.split("---\n")[1]
        self.assertIn("kaj je novega", head)
        self.assertIn("v9.9.9", head)
        self.assertLess(len(head), 600, "the short index stays short")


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
        version = json.loads(self.read("docs/whats-new-corrections.json"))["version"]
        self.assertIn(version, description)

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
