#!/usr/bin/env python3
"""Tests of scripts/gate_links.py (the links step of the gate, docs/specs/factory.md section 11.2): temporary git repositories, no network."""
import os, subprocess, sys, tempfile, unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "gate_links.py")


class Links(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="kagent-gate-links.")
        self.addCleanup(self.temp.cleanup)
        self.root = os.path.join(self.temp.name, "repo")
        os.mkdir(self.root)
        self.git("init", "-q", "-b", "master")
        self.write(".gitignore", "plans/\n/target\n*.secret\n")
        self.write("docs/there.md", "here\n")
        self.commit()

    def git(self, *args):
        subprocess.run(["git", "-C", self.root, "-c", "user.name=t", "-c", "user.email=t@t", *args], check=True, capture_output=True)

    def write(self, path, text):
        full = os.path.join(self.root, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w", encoding="utf-8") as handle:
            handle.write(text)

    def commit(self):
        self.git("add", "-A")
        self.git("commit", "-qm", "c")

    def run_step(self, base="HEAD", root=None):
        command = [sys.executable, SCRIPT, "--root", root or self.root] + ([] if base is None else ["--base", base])
        run = subprocess.run(command, capture_output=True, text=True, timeout=60)
        return run.returncode, run.stdout

    def passes(self, text, base="HEAD"):
        self.write("docs/a.md", text)
        code, out = self.run_step(base)
        self.assertEqual(code, 0, out)
        return out

    def fails(self, text, *findings):
        self.write("docs/a.md", text)
        code, out = self.run_step()
        self.assertEqual(code, 1, out)
        for finding in findings:
            self.assertIn(finding, out)
        self.assertEqual(len(out.strip().split("\n")), len(findings) + 1, out)

    def test_a_link_to_a_missing_file_fails(self):
        self.fails("one\n[x](gone.md) and ![i](<no pic.png> \"title\")\n\n[ref]: nowhere.md\n",
                   "docs/a.md:2: gone.md: no such file", "docs/a.md:2: <no pic.png>: no such file", "docs/a.md:4: nowhere.md: no such file")

    def test_a_link_text_with_brackets_or_over_two_lines_is_read(self):
        self.fails("[a [b] c](one.md)\n\n[long\ntext](two.md)\n\n[![badge](there.md)](three.md)\n",
                   "docs/a.md:1: one.md", "docs/a.md:4: two.md", "docs/a.md:6: three.md")

    def test_a_link_in_a_tracked_file_is_reported_after_the_commit(self):
        self.write("docs/a.md", "[x](gone.md)\n")
        self.commit()
        code, out = self.run_step()
        self.assertEqual(code, 1, out)
        self.assertIn("docs/a.md:1: gone.md: no such file", out)

    def test_a_link_to_an_ignored_path_fails(self):
        self.write("plans/p.md", "p\n")
        self.fails("[p](../plans/p.md)\n[absent](../plans/q.md)\n[s](k.secret)\n",
                   "docs/a.md:1: ../plans/p.md: git ignores", "docs/a.md:2: ../plans/q.md: git ignores", "docs/a.md:3: k.secret: git ignores")

    def test_a_tracked_file_that_an_ignore_pattern_matches_passes(self):
        self.write("docs/kept.secret", "k\n")
        self.git("add", "-f", "docs/kept.secret")
        self.passes("[k](kept.secret)\n")

    def test_a_link_inside_inline_code_or_a_fence_is_not_read(self):
        out = self.passes("write `[x](gone.md)` or ``a ` [y](gone.md)``\nand a span `over\n[z](gone.md) lines`\n\n"
                          "```md\n[x](gone.md)\n```\n\n~~~~\n~~~\n[x](gone.md)\n~~~~\n\n- item:\n\n      ```\n      [x](gone.md)\n      ```\n"
                          "> ```\n> [x](gone.md)\n> ```\n")
        self.assertIn(" 0 links", out)

    def test_a_link_after_a_closed_fence_or_a_lone_backtick_is_read(self):
        self.fails("```\ncode\n```\n[x](one.md)\n\n- a lone ` here\n- [y](two.md) and ` there\n", "docs/a.md:4: one.md", "docs/a.md:7: two.md")

    def test_a_web_link_and_an_anchor_are_not_checked(self):
        out = self.passes("[w](https://example.org/x.md) [h](http://x) [m](mailto:a@b.c) [a](#part) [p](//host/x) <https://example.org>\n")
        self.assertIn(" 0 links", out)

    def test_a_link_with_an_anchor_checks_the_file(self):
        self.passes("[t](there.md#part) [q](there.md?raw=1) [d](../docs/) [r](/docs/there.md) [root](..) [e](th%65re.md)\n")
        self.fails("[t](gone.md#part)\n", "docs/a.md:1: gone.md#part: no such file")

    def test_a_link_outside_the_repository_fails(self):
        self.write("../outside.md", "o\n")
        os.symlink(self.temp.name, os.path.join(self.root, "docs", "up"))
        self.fails("[o](../../outside.md)\n[s](up/outside.md)\n", "docs/a.md:1: ../../outside.md: leads outside", "docs/a.md:2: up/outside.md: leads outside")

    def test_a_target_is_never_run_and_a_pathspec_is_only_a_name(self):
        self.fails("[c](:(top)x.md)\n[s]($(touch${IFS}made).md)\n", "docs/a.md:1: :(top)x.md: no such file", "docs/a.md:2: $(touch${IFS}made).md: no such file")
        self.assertFalse(os.path.exists(os.path.join(self.root, "made")))

    def test_an_added_backticked_plans_path_fails(self):
        self.fails("see `plans/p.md`\nrun `cat ./target/x --in=plans/q`\n",
                   "docs/a.md:1: plans/p.md: git ignores plans/", "docs/a.md:2: target/x: git ignores target/", "docs/a.md:2: plans/q: git ignores plans/")

    def test_a_backticked_path_elsewhere_passes(self):
        self.passes("`docs/there.md` `web/target` `/target/x` `~/plans/x` `plans` `https://x/plans/y` and plans/p.md in plain words\n\n```\n`plans/p.md`\n```\n")

    def test_the_same_line_with_git_ignored_passes(self):
        self.passes("the git-ignored `plans/p.md`\n\nyour local `plans/p.md`.\n\nit stays local: `plans/`\n")

    def test_a_word_that_only_contains_local_does_not_excuse(self):
        self.fails("a local-model `plans/p.md`\n\nlocally `plans/local/x`\n", "docs/a.md:1: plans/p.md", "docs/a.md:3: plans/local/x")

    def test_an_old_backticked_plans_path_is_not_reported(self):
        self.write("docs/old.md", "see `plans/p.md`\nsecond\n")
        self.commit()
        self.git("tag", "old")
        self.write("docs/old.md", "see `plans/p.md`\nsecond\nthird\n")
        code, out = self.run_step("old")
        self.assertEqual(code, 0, out)
        self.git("mv", "docs/old.md", "docs/renamed [1].md")
        self.commit()
        code, out = self.run_step("old")
        self.assertEqual(code, 0, out)
        self.assertIn("1 added lines", out)

    def test_a_committed_added_line_is_counted_from_the_fork_point(self):
        self.git("checkout", "-qb", "feature")
        self.write("docs/there.md", "here\nsee `plans/p.md`\n")
        self.commit()
        self.git("checkout", "-q", "master")
        self.write("docs/other.md", "see `plans/on-master.md`\n")
        self.commit()
        self.git("checkout", "-q", "feature")
        code, out = self.run_step("master")
        self.assertEqual(code, 1, out)
        self.assertIn("docs/there.md:2: plans/p.md", out)
        self.assertNotIn("on-master", out)

    def test_a_base_that_cannot_be_found_fails(self):
        for base in ("no-such-ref", "", "--all"):
            code, out = self.run_step_with(base)
            self.assertEqual(code, 2, out)
            self.assertIn("is not found", out)
        self.git("checkout", "-q", "--orphan", "alone")
        self.git("commit", "-qm", "alone")
        self.git("checkout", "-q", "master")
        code, out = self.run_step("alone")
        self.assertEqual(code, 2, out)
        self.assertIn("no common ancestor", out)

    def run_step_with(self, base):
        run = subprocess.run([sys.executable, SCRIPT, "--root", self.root, f"--base={base}"], capture_output=True, text=True, timeout=60)
        return run.returncode, run.stdout

    def test_the_real_tree_passes(self):
        code, out = self.run_step(base=None, root=os.path.dirname(HERE))
        self.assertEqual(code, 0, out)


if __name__ == "__main__":
    unittest.main()
