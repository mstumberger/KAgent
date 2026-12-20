#!/usr/bin/env python3
"""Tests of the entry files of "what is new": scripts/whats_new_entries.py, the branch rule and the shipped files (docs/specs/whats-new.md sections 2, 5, 8).

No network, no model, no root. Throwaway git repositories under folders of their own; nothing of the real checkout is changed:

    python3 scripts/test-whats-new-entries.py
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
import whats_new_entries as ent


def run(*cmd, cwd):
    done = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if done.returncode != 0:
        raise AssertionError(f"{cmd}: {done.stderr}")
    return done.stdout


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

    def test_the_generator_walks_the_fixture_of_refused_text_like_the_daemon_and_the_page(self):
        fixture = json.loads(pathlib.Path(HERE, "fixtures/whats-new-hostile.json").read_text(encoding="utf-8"))
        for row in fixture["refused"]:
            self.assertIsNotNone(ent.hostile(row["text"]), f"refused: {row['why']}")
        for row in fixture["accepted"]:
            self.assertIsNone(ent.hostile(row["text"]), f"accepted: {row['why']}")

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

    def listed(self, **k):
        """A tree whose base commit already holds the entries and the generated files."""
        t = self.tree(**k)
        t.generate()
        t.commit("Docs: entries")
        t.git("tag", "-f", "base")
        return t

    def subject(self, t, s):
        t.git("commit", "-q", "--allow-empty", "-m", s)

    def test_the_subjects_of_this_repository_are_read_as_they_are_written(self):
        not_features = [
            "Media jobs: spec", "Agent conduct: spec for starting programs, installs, and saying what it is doing", "Media jobs: TODO and milestone",
            "What's new: docs and TODO", "Time tracker: tests and docs after the second security review", "Home Assistant: tests, docs and TODO for K5",
            "Local speech: spec for whisper.cpp and Piper as programs KAgent runs (V2)", "Coders: spec corrections after the security review",
            "Tests: more", "Docs: a page", "Gate: the step", "Review: a finding", "Hygiene: one", 'Revert "Voice: x"', "Merge branch x",
        ]
        features = [
            "Media jobs: a job's lock lives as long as anyone holds it", "Media jobs: a cut answer at the deadline stays retryable, a Telegram card is the owner's answer",
            "Voice: fix a crash", "Voice: a speaker test in Settings", "Agent loop: daemon notes carry a session tag", "What's new: the page under Settings",
        ]
        for s in not_features:
            self.assertFalse(ent.is_feature(s), s)
        for s in features:
            self.assertTrue(ent.is_feature(s), s)

    def test_a_feature_without_an_entry_file_fails_and_names_the_subject(self):
        t = self.listed()
        self.subject(t, "Voice: a new thing")
        done = t.run("--check")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("Voice: a new thing", done.stderr)
        self.assertIn("no-entry", done.stderr, "the way out is named")

    def test_an_entry_file_even_an_untracked_one_satisfies_the_rule(self):
        t = self.listed()
        self.subject(t, "Voice: a new thing")
        t.put("docs/whats-new/v9.9.9/second.json", {**GOOD, "title": "A second page"})
        self.assertEqual(t.run().returncode, 0)
        done = t.run("--check")
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_a_branch_of_documents_and_tests_alone_passes(self):
        t = self.listed()
        for s in ("Media jobs: spec", "Media jobs: TODO and milestone", "Media jobs: tests and docs after the review", "Gate: x", "Review: y", "Tests: z"):
            self.subject(t, s)
        done = t.run("--check")
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_a_fix_needs_the_no_entry_file_and_the_gate_says_why(self):
        t = self.listed()
        self.subject(t, "Media jobs: a job's lock lives as long as anyone holds it")
        self.assertNotEqual(t.run("--check").returncode, 0, "a fix is not told from its words")
        t.put("docs/whats-new/v9.9.9/no-entry/lock-fix.txt", "A fix inside the job store, nothing a user sees.\n")
        done = t.run("--check")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("no entry: A fix inside the job store, nothing a user sees.", done.stdout)
        self.assertEqual(t.run().returncode, 0)
        self.assertFalse("no-entry" in pathlib.Path(t.dir, "docs/whats-new/list.json").read_text(), "the list ignores the folder")

    def test_a_no_entry_sentence_is_text_like_the_rest(self):
        for bad in ("See http://x.example", "x" * 201, "", "Two\nlines", "A <b> tag"):
            with self.subTest(bad[:20]):
                t = self.listed()
                self.subject(t, "Voice: a fix")
                t.put("docs/whats-new/v9.9.9/no-entry/bad.txt", bad)
                done = t.run("--check")
                self.assertNotEqual(done.returncode, 0)
                self.assertIn("no-entry/bad.txt", done.stderr)
        t = self.listed()
        t.put("docs/whats-new/v9.9.9/no-entry/Bad Name.txt", "ok")
        self.assertNotEqual(t.run("--check").returncode, 0, "the name is checked")

    def test_generated_files_and_version_json_alone_do_not_count(self):
        t = self.listed()
        self.subject(t, "Voice: a new thing")
        meta = json.loads(pathlib.Path(t.dir, "docs/whats-new/v9.9.9/version.json").read_text())
        meta["lines"].append({"area": "Voice", "text": "KAgent can listen.", "notTried": False})
        t.put("docs/whats-new/v9.9.9/version.json", meta)
        self.assertEqual(t.run().returncode, 0, "list.json and WHATS-NEW.md change with it")
        done = t.run("--check")
        self.assertNotEqual(done.returncode, 0, "no entry file of its own")
        self.assertIn("Voice: a new thing", done.stderr)

    def test_the_base_is_the_fork_point_never_a_moving_tip(self):
        t = self.tree()
        t.generate()
        t.commit("Docs: entries")
        t.git("branch", "moving")
        # the moving ref gets an entry after the branch left it: it must not count for the branch
        t.git("checkout", "-q", "moving")
        t.put("docs/whats-new/v9.9.9/later.json", {**GOOD, "title": "Later"})
        t.run()
        t.commit("Voice: later feature of master")
        t.git("checkout", "-q", "main")
        self.subject(t, "Voice: my feature")
        done = subprocess.run([sys.executable, SCRIPT, "--repo", t.dir, "--base", "moving", "--check"], capture_output=True, text=True)
        self.assertNotEqual(done.returncode, 0, "the entry of the moving tip is not this branch's")
        self.assertIn("Voice: my feature", done.stderr)

    def test_a_stacked_branch_needs_an_entry_of_its_own(self):
        t = self.listed()
        self.subject(t, "Voice: lower feature")
        t.put("docs/whats-new/v9.9.9/lower.json", {**GOOD, "title": "Lower"})
        t.run()
        t.commit("Voice: the lower entry")
        t.git("tag", "lower")
        self.subject(t, "Voice: upper feature")
        upper = subprocess.run([sys.executable, SCRIPT, "--repo", t.dir, "--base", "lower", "--check"], capture_output=True, text=True)
        self.assertNotEqual(upper.returncode, 0, "the lower branch's entry does not count for the upper one")
        both = t.run("--check")
        self.assertEqual(both.returncode, 0, "against the bottom, the lower entry is in the range")

    def test_a_base_that_cannot_be_found_fails_clearly(self):
        t = self.listed()
        done = subprocess.run([sys.executable, SCRIPT, "--repo", t.dir, "--base", "no-such-ref", "--check"], capture_output=True, text=True)
        self.assertNotEqual(done.returncode, 0)
        self.assertTrue(done.stderr.startswith("whats-new:") and "no common ancestor" in done.stderr, done.stderr)
        t.git("checkout", "-q", "--orphan", "unrelated")
        t.git("commit", "-q", "--allow-empty", "-m", "Docs: elsewhere")
        t.git("checkout", "-q", "main")
        done = subprocess.run([sys.executable, SCRIPT, "--repo", t.dir, "--base", "unrelated", "--check"], capture_output=True, text=True)
        self.assertNotEqual(done.returncode, 0, "an unrelated ref never passes")
        self.assertIn("no common ancestor", done.stderr)

    def test_a_base_equal_to_head_has_nothing_to_look_at(self):
        t = self.listed()
        self.subject(t, "Voice: a feature")
        done = subprocess.run([sys.executable, SCRIPT, "--repo", t.dir, "--base", "HEAD", "--check"], capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_the_key_order_of_an_entry_does_not_change_the_list(self):
        a = self.tree(entries={"a-page": dict(GOOD)})
        b = self.tree(entries={"a-page": dict(reversed(list(GOOD.items())))})
        a.generate()
        b.generate()
        self.assertEqual(pathlib.Path(a.dir, "docs/whats-new/list.json").read_bytes(), pathlib.Path(b.dir, "docs/whats-new/list.json").read_bytes())

    def test_the_text_after_a_colon_starts_in_lower_case_unless_it_is_a_name(self):
        t = self.tree(entries={"a": {**GOOD, "title": "One", "text": "A page in Settings."}, "b": {**GOOD, "title": "Two", "text": "KAgent shows a page."}})
        t.generate()
        md = pathlib.Path(t.dir, "docs/WHATS-NEW.md").read_text()
        self.assertIn("- One: a page in Settings.", md)
        self.assertIn("- Two: KAgent shows a page.", md)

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


if __name__ == "__main__":
    unittest.main(verbosity=1)
