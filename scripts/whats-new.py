#!/usr/bin/env python3
"""Make "what is new" from the entry files, check it, or draft entries from the history.

    python3 scripts/whats-new.py                       write docs/whats-new/list.json, docs/WHATS-NEW.md, skills/whats-new/SKILL.md
    python3 scripts/whats-new.py --check [--base REF]  fail when a file is stale, an entry is invalid or a feature branch has no entry
    python3 scripts/whats-new.py --draft [--base REF]  print proposed lines from the history; writes nothing

The source is docs/whats-new/<version>/ (docs/specs/whats-new.md sections 2 and 8); scripts/whats_new_entries.py holds the rules. The
draft reads the commit subjects between two refs and the "Built:" lines of docs/TODO.md that are new between them, with
docs/whats-new-corrections.json. No model, no network, no clock.
"""
import argparse
import json
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from whats_new_entries import AREAS, AREA_OF, INTERNAL, ORDER, OTHER, SKIPPED_PREFIXES, Failure, check, git, offenders, render, write


def plain(text):
    """Backticks off, and a bracket that holds a code word gone; the rest stays as written."""
    text = re.sub(r"^(?:[A-Z]{1,3}-?\d+|\d+[a-z]?)\s+", "", text.strip()).replace("`", "")
    text = re.sub(r"\s*\(([^()]*)\)", lambda m: "" if offenders(m.group(1)) else m.group(0), text)
    text = re.sub(r"\s+", " ", text).strip(" ;,")
    head, sep, tail = text.partition(": ")
    if sep and len(head.split()) >= 3 and len(text) > 90:  # a long item keeps its heading, the rest is detail
        text = head
    if len(text) > 170 and "; " in text[:170]:
        text = text[: text.rindex("; ", 0, 170)]
    return text


def sentence(text):
    text = text.strip()
    text = text[:1].upper() + text[1:]
    return text if text.endswith((".", "!", "?")) else text + "."


def commits(repo, base, head):
    """(subject) of every commit in base..head, newest first."""
    out = git(repo, "log", "--format=%s", f"{base}..{head}")
    return [s for s in out.splitlines() if s.strip()]


def split_subject(subject):
    prefix, sep, rest = subject.partition(": ")
    return (prefix, rest) if sep else ("", subject)


def todo_items(repo, base, head, path, worktree=False):
    """The to-do items whose Built or Not verified lines are new between the refs: (title, not_tried)."""
    def read(ref):
        if worktree and ref == head:  # the file as it is on disk, before the commit that holds it
            full = os.path.join(repo, path)
            return open(full, encoding="utf-8").read() if os.path.exists(full) else ""
        done = subprocess.run(["git", "-C", repo, "show", f"{ref}:{path}"], capture_output=True, text=True)
        return done.stdout if done.returncode == 0 else ""
    old, new = set(read(base).splitlines()), read(head)
    items, cur = [], None
    for line in new.splitlines() + ["- [ ] end"]:
        if re.match(r"- \[[ x]\] ", line):
            if cur:
                items.append(cur)
            cur = {"head": [line[6:]], "rest": [], "lines": [line]}
        elif cur is not None and line.startswith("  "):
            (cur["rest"] if re.match(r"\s+(Built|Not built|Not verified)", line) or cur["rest"] else cur["head"]).append(line.strip())
            cur["lines"].append(line)
        elif cur is not None and not line.strip():
            continue
        elif cur is not None:
            items.append(cur)
            cur = None
    out = []
    for it in items:
        body = " ".join(it["rest"])
        if not re.search(r"Built:", body) or all(l in old for l in it["lines"]):
            continue
        title = " ".join(it["head"])
        title = re.split(r"(?<=[.!?])\s", title, maxsplit=1)[0]
        out.append((title, bool(re.search(r"not verified", body, re.I))))
    return out


def area_of_title(title):
    first = re.split(r"[:,(]", title, maxsplit=1)[0].strip()
    for prefix, area in AREA_OF.items():
        if first.lower().startswith(prefix.lower()):
            return area
    return OTHER


def load_corrections(path):
    if not os.path.exists(path):
        return {"version": "", "summary": {}, "skip": [], "words": {}, "area": {}, "group": [], "merge": {}, "todo": {}}
    data = json.load(open(path, encoding="utf-8"))
    unknown = set(data) - {"version", "summary", "skip", "words", "area", "group", "merge", "todo"}
    if unknown:
        raise Failure(f"{path}: unknown keys {sorted(unknown)}")
    for key, empty in (("summary", {}), ("skip", []), ("words", {}), ("area", {}), ("group", []), ("merge", {}), ("todo", {})):
        data.setdefault(key, empty)
    return data


def build(repo, base, head, corr_path, todo_path="docs/TODO.md", worktree=False):
    """(entries by area, version, summaries by area, leftovers). Entries are (text, not_tried)."""
    corr = load_corrections(corr_path)
    subjects = commits(repo, base, head)
    items = todo_items(repo, base, head, todo_path, worktree)
    titles = [t for t, _ in items]
    known = set(subjects) | set(titles)
    # A correction that names something that is not there any more fails (the file is kept honest).
    named = list(corr["skip"]) + list(corr["words"]) + list(corr["area"]) + [s for g in corr["group"] for s in g.get("subjects", [])]
    gone = [n for n in named if n not in known]
    gone += [t for t in corr["todo"] if t not in titles]
    for g in corr["group"]:
        if not g.get("sentence") or not g.get("subjects") or g.get("area") not in AREAS and g.get("area") != OTHER:
            raise Failure(f"{corr_path}: a group needs an area, subjects and a sentence: {g}")
    bad_area = [a for a in list(corr["area"].values()) + list(corr["todo"].values()) + list(corr["summary"]) if a not in ORDER]
    if gone or bad_area:
        raise Failure(f"{corr_path} names what does not exist: " + "; ".join([f"'{n}'" for n in gone] + [f"area '{a}'" for a in bad_area]))
    prefixes = {split_subject(x)[0] for x in subjects if split_subject(x)[0]}
    no_prefix = [p for p in corr["merge"] if p not in prefixes]
    if no_prefix:
        raise Failure(f"{corr_path} names what does not exist: " + "; ".join(f"prefix '{p}'" for p in no_prefix))
    for p, v in corr["merge"].items():
        if not isinstance(v, dict) or not isinstance(v.get("lines"), list):
            raise Failure(f"{corr_path}: merge '{p}' needs {{\"lines\": [...]}} (an empty list leaves the prefix out) and may have an area")
        if v.get("area", AREA_OF.get(p, OTHER)) not in ORDER:
            raise Failure(f"{corr_path}: merge '{p}' names an area that does not exist")
    grouped = {s for g in corr["group"] for s in g["subjects"]}
    merged_done = set()
    by_area = {a: [] for a in ORDER}
    leftovers, done_groups = [], set()
    for subject in subjects:
        if subject in corr["skip"]:
            continue
        for gi, g in enumerate(corr["group"]):
            if subject in g["subjects"]:
                if gi not in done_groups:  # the group stands where its newest member stands
                    done_groups.add(gi)
                    by_area[g["area"]].append((sentence(g["sentence"]), False))
                break
        else:
            prefix, rest = split_subject(subject)
            if prefix in corr["merge"] and subject not in corr["words"]:
                if prefix not in merged_done:  # one block at the place of the newest subject of that prefix
                    merged_done.add(prefix)
                    m = corr["merge"][prefix]
                    by_area[m.get("area") or AREA_OF.get(prefix, OTHER)] += [(sentence(x), False) for x in m["lines"]]
                continue
            if subject in grouped or prefix in SKIPPED_PREFIXES or not prefix or INTERNAL.search(rest):
                continue
            text = corr["words"].get(subject) or plain(f"{prefix}: {rest}")
            if subject not in corr["words"] and offenders(text):
                leftovers.append(subject)
                continue
            by_area[corr["area"].get(subject) or AREA_OF.get(prefix, OTHER)].append((sentence(text), False))
    for title, not_tried in items:
        if title in corr["skip"]:
            continue
        text = corr["words"].get(title) or plain(title)
        if title not in corr["words"] and offenders(text):
            leftovers.append(title)
            continue
        by_area[corr["todo"].get(title) or area_of_title(title)].append((sentence(text), not_tried))
    for entries in by_area.values():  # one sentence once, in the order it first stands
        seen, kept = set(), []
        for e in entries:
            if e[0] not in seen:
                seen.add(e[0])
                kept.append(e)
        entries[:] = kept
    return by_area, corr["version"], corr["summary"], leftovers


def draft(args, path):
    """The proposed lines from the history, on stdout. Nothing is written."""
    by_area, version, summary, leftovers = build(args.repo, args.base, args.head, path(args.corrections), worktree=args.todo_worktree)
    if not version:
        raise Failure("the corrections file needs a version")
    if leftovers:
        print(f"whats-new: {len(leftovers)} entries need words of their own (a file name, a code or a branch in them):", file=sys.stderr)
        for s in leftovers:
            print(f"  {s}", file=sys.stderr)
        if args.strict:
            raise Failure("--strict: entries are left without plain words")
    sys.stdout.write(render(by_area, version, summary))


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    root = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True).stdout.strip() or "."
    ap.add_argument("--repo", default=root)
    ap.add_argument("--base", default="master")
    ap.add_argument("--head", default="HEAD")
    ap.add_argument("--check", action="store_true", help="fail when a generated file is stale, an entry is invalid or a feature has no entry")
    ap.add_argument("--draft", action="store_true", help="print proposed lines from the history and the to-do list; writes nothing")
    ap.add_argument("--corrections", default="docs/whats-new-corrections.json", help="used by --draft only")
    ap.add_argument("--todo-worktree", action="store_true", help="--draft: read docs/TODO.md as it is on disk, not as the head commit holds it")
    ap.add_argument("--strict", action="store_true", help="--draft: fail while an entry is left without plain words")
    args = ap.parse_args(argv)
    path = lambda p: p if os.path.isabs(p) else os.path.join(args.repo, p)
    try:
        if args.draft:
            draft(args, path)
        elif args.check:
            print(f"whats-new: {check(args.repo, args.base)}")
        else:
            pics, size = write(args.repo)
            print(f"whats-new: written ({pics} pictures, {size} bytes)")
    except Failure as e:
        print(f"whats-new: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
