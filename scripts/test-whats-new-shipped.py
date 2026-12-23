#!/usr/bin/env python3
"""Tests of the files of this checkout that "what is new" ships: the list, the skill, the pages and what the first list said (docs/specs/whats-new.md section 5).

No network, no model, no root:

    python3 scripts/test-whats-new-shipped.py
"""
import importlib.util
import json
import os
import pathlib
import re
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
spec = importlib.util.spec_from_file_location("whats_new", os.path.join(HERE, "whats-new.py"))
wn = importlib.util.module_from_spec(spec)
spec.loader.exec_module(wn)
import whats_new_entries as ent


def covered(line, entries):
    """A line of the first list may leave version.json only when an entry says most of its words (a part that reworks the lines)."""
    words = set(re.findall(r"[a-z]{4,}", line.lower()))
    return any(len(words & set(re.findall(r"[a-z]{4,}", " ".join([e["title"], e["text"], *e["steps"]]).lower()))) >= 0.5 * max(len(words), 1) for e in entries)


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

    def test_the_migrated_list_keeps_every_line_of_the_first_list_unless_an_entry_covers_it(self):
        old = [l[2:] for l in self.read("scripts/whats-new-first-list.md").splitlines() if l.startswith("- ")]
        meta = json.loads(self.read("docs/whats-new/v0.0.3/version.json"))
        kept = {l["text"] for l in meta["lines"]}
        entries = [e for e in (json.loads(pathlib.Path(ROOT, "docs/whats-new/v0.0.3", f).read_text()) for f in os.listdir(os.path.join(ROOT, "docs/whats-new/v0.0.3")) if f.endswith(".json") and f != "version.json")]
        gone = [l for l in old if re.sub(r" \(not tried for real yet\)\.$", ".", l) not in kept]
        for line in gone:
            self.assertTrue(covered(line, entries), f"a line of the first list is gone and no entry covers it: {line}")

    def test_no_line_of_a_version_repeats_what_a_feature_says(self):
        base = os.path.join(ROOT, "docs/whats-new")
        for version in sorted(d for d in os.listdir(base) if os.path.isdir(os.path.join(base, d))):
            folder = os.path.join(base, version)
            entries = [json.loads(pathlib.Path(folder, f).read_text(encoding="utf-8")) for f in os.listdir(folder) if f.endswith(".json") and f != "version.json"]
            for line in json.loads(pathlib.Path(folder, "version.json").read_text(encoding="utf-8"))["lines"]:
                self.assertFalse(covered(line["text"], entries), f"{version}: a line says what an entry says, leave it out of version.json: {line['text']}")

    def test_every_picture_of_an_entry_has_a_showcase_scene_that_makes_it(self):
        scenes = set()
        for f in os.listdir(os.path.join(HERE, "showcase")):
            if f.endswith(".py"):
                scenes |= set(re.findall(r'scene\("([a-z0-9-]+)"', pathlib.Path(HERE, "showcase", f).read_text(encoding="utf-8")))
        named = {p for v in ent.load(ROOT) for e in v["features"] for p in e["pictures"]}
        self.assertEqual(named, scenes, "take-screenshots.py --showcase makes exactly the pictures the entries name")

    def test_what_covers_means_an_entry_says_most_of_the_words(self):
        entry = {"title": "Talk to KAgent", "text": "You can talk to KAgent live and it greets you.", "steps": ["Press the microphone."]}
        self.assertTrue(covered("You can talk to KAgent live: it greets you when you start listening.", [entry]))
        self.assertFalse(covered("A guard for threats on your home network, through your router.", [entry]))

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


if __name__ == "__main__":
    unittest.main(verbosity=1)
