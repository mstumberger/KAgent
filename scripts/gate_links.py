#!/usr/bin/env python3
"""The links step of scripts/gate.sh (docs/specs/factory.md section 11.2), on the Markdown files that are tracked, or new and not ignored.

Usage: gate_links.py [--root DIR] [--base REF]
Rule 1: every Markdown link or image leads to a path that exists inside the repository and that git does not ignore. Fenced blocks and inline
code are not read; web links, mail links and anchors are not checked.
Rule 2 (only with --base): no line added since the fork point of HEAD and REF names, in backticks, a path under a top folder git ignores,
unless the line says git-ignored or local.
Prints `file:line: target: why` for each finding and a line with the counts last. Exit status 0 when there is no finding, 1 with findings,
2 when it cannot check (a base that is not found included). File names and link targets are data: they never go through a shell."""
import argparse, os, re, subprocess, sys
from urllib.parse import unquote

DEST = r"(<[^<>\n]*>|(?:\\.|[^\s()\\]|\((?:\\.|[^\s()\\])*\))+)"
TITLE = r"""(?:\s+(?:"[^"]*"|'[^']*'|\([^()]*\)))?"""
INLINE = re.compile(r"(?<!\\)\]\(\s*" + DEST + TITLE + r"\s*\)")
REFERENCE = re.compile(r"^[ \t]{0,3}(?:>[ \t]*)*\[(?!\^)(?:\\.|[^\]\\\n])+\]:[ \t]*" + DEST + TITLE + r"[ \t]*$", re.M)
FENCE = re.compile(r"^[ \t]*(?:>[ \t]*)*(?:(?:[-*+]|\d+[.)])[ \t]+)?(`{3,}|~{3,})(.*)$")
NEW_BLOCK = re.compile(r"^[ \t]*(?:[-*+][ \t]|\d+[.)][ \t]|#|\|)")
ONE_LINE = re.compile(r"^[ \t]*(?:#|\|)")
EXCUSE = re.compile(r"(?<![\w/.-])(?:git-ignored|local)(?![\w/-]|\.\w)")
SCHEME = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]+:")
HUNK = re.compile(r"^@@ -\S+ \+(\d+)(?:,(\d+))? @@")


class CannotCheck(Exception):
    pass


def git(root, *args, stdin=None, good=(0,)):
    # The owner's own global ignore file is left out, so the result is the same on every clone.
    run = subprocess.run(["git", "-C", root, "-c", "core.excludesFile=/dev/null", *args], input=stdin, capture_output=True)
    if run.returncode not in good:
        raise CannotCheck(f"git {args[0]} failed: {run.stderr.decode(errors='replace').strip()}")
    return run.stdout


def names(raw):
    return [os.fsdecode(n) for n in raw.split(b"\0") if n]


def ignored(root, paths):
    """Those of the paths (relative to the root) that git ignores. A tracked path is never one."""
    if not paths:
        return set()
    # "./" in front: a name that starts with ":" is a name, not a pathspec.
    stdin = b"".join(b"./" + os.fsencode(p) + b"\0" for p in sorted(paths))
    return {n[2:] for n in names(git(root, "check-ignore", "--stdin", "-z", stdin=stdin, good=(0, 1)))}


def chunks(lines):
    """(number of the first line, text) of every block outside a fenced block: inline code and links can run over its lines."""
    start, block, fence = 0, [], ""
    for number, line in enumerate(lines, 1):
        mark = FENCE.match(line)
        if fence:
            if mark and mark[1].startswith(fence) and not mark[2].strip():
                fence = ""
            continue
        opens = bool(mark) and not (mark[1][0] == "`" and "`" in mark[2])
        if block and (opens or not line.strip() or NEW_BLOCK.match(line) or ONE_LINE.match(block[-1])):
            yield start, "\n".join(block)
            block = []
        if opens:
            fence = mark[1]
        elif line.strip():
            start = start if block else number
            block.append(line)
    if block:
        yield start, "\n".join(block)


def code_spans(text):
    """(start, end, content start, content end) of every inline code span: a run of backticks closes with a run of the same length."""
    runs = [(m.start(), m.end()) for m in re.finditer("`+", text)]
    i = 0
    while i < len(runs):
        a, b = runs[i]
        before = text[:a]
        if (len(before) - len(before.rstrip("\\"))) % 2:
            a += 1
        close = next((j for j in range(i + 1, len(runs)) if runs[j][1] - runs[j][0] == b - a), None) if b > a else None
        if close is None:
            i += 1
            continue
        yield a, runs[close][1], b, runs[close][0]
        i = close + 1


def local_path(target):
    """The file part of a link target, or None for what is not checked (web, mail, anchor only)."""
    if target.startswith("<"):
        target = target[1:-1]
    if not target or target.startswith(("#", "//")) or SCHEME.match(target):
        return None
    target = re.split(r"[#?]", target, maxsplit=1)[0]
    return unquote(re.sub(r"\\([!-/:-@\[-`{-~])", r"\1", target)) or None


def resolve(root, source, path):
    """(path relative to the root, None) or (None, why it is refused). A path that starts with "/" is from the root, as on GitHub."""
    base = "" if path.startswith("/") else os.path.dirname(source)
    rel = os.path.normpath(os.path.join(base, path.lstrip("/")) or ".")
    if "\0" in rel:
        return None, "no such file"
    inside = os.path.realpath(root)
    real = os.path.realpath(os.path.join(root, rel))
    if rel == ".." or rel.startswith("../") or os.path.commonpath([inside, real]) != inside:
        return None, "leads outside the repository"
    # git cannot be asked about a path beyond a symbolic link: ask about the place it leads to.
    if os.path.dirname(rel) and os.path.realpath(os.path.join(root, os.path.dirname(rel))) != os.path.join(inside, os.path.dirname(rel)):
        rel = os.path.relpath(real, inside)
    return rel + ("/" if path.endswith("/") and rel != "." else ""), None


def named_paths(content):
    """(position, word, top folder) of every word of a code span that reads as a path under a folder of the root."""
    for word in re.finditer(r"[^\s=]+", content):
        path = word[0].strip("\"'()[]{},;:")
        while path.startswith("./"):
            path = path[2:]
        top, slash, _ = path.partition("/")
        if slash and top not in ("", ".", "..") and "://" not in path and not top.startswith(("~", "$")) and "\0" not in path:
            yield word.start(), path, top


def scan(source, lines, added):
    """The links of a file as (line, target) and, of its added lines, the paths named in backticks as (line, path, top folder)."""
    links, mentions = [], []
    for first, text in chunks(lines):
        masked = list(text)
        for a, b, content_a, content_b in code_spans(text):
            masked[a:b] = [c if c == "\n" else " " for c in text[a:b]]
            for position, path, top in named_paths(text[content_a:content_b]):
                number = first + text.count("\n", 0, content_a + position)
                if number in added and not EXCUSE.search(lines[number - 1]):
                    mentions.append((number, path, top))
        masked = "".join(masked)
        found = [m for m in INLINE.finditer(masked) if "[" in masked[: m.start()]] + list(REFERENCE.finditer(masked))
        links += [(first + masked.count("\n", 0, m.start(1)), m[1]) for m in found]
    return links, mentions


def added_lines(root, base, files, untracked):
    """{file: numbers of the lines added since the fork point of HEAD and base}; a renamed file only has what changed in it."""
    try:
        commit = git(root, "rev-parse", "--verify", "--quiet", "--end-of-options", base + "^{commit}").decode().strip()
        fork = git(root, "merge-base", commit, "HEAD").decode().strip()
    except CannotCheck:
        raise CannotCheck(f"base '{base}' is not found, or has no common ancestor with HEAD")
    fields = iter(names(git(root, "diff", "--name-status", "-z", "-M", fork, "--")))
    changed = {}
    for status in fields:
        paths = [next(fields)] + ([next(fields)] if status[0] in "RC" else [])
        changed[paths[-1]] = paths
    added = {f: range(1, sys.maxsize) for f in untracked}
    for f in files:
        if f in changed and f not in added:
            diff = git(root, "--literal-pathspecs", "diff", "-U0", "-M", "--no-color", "--no-ext-diff", "--no-textconv", fork, "--", *changed[f])
            hunks = [HUNK.match(line) for line in diff.decode(errors="replace").split("\n")]
            added[f] = {n for h in hunks if h for n in range(int(h[1]), int(h[1]) + int(h[2] or 1))}
    return added


def check(root, base):
    """(findings, counts line). A finding is (file, line, target, why)."""
    untracked = set(names(git(root, "ls-files", "-z", "-o", "--exclude-standard", "--", "*.md")))
    listed = set(names(git(root, "ls-files", "-z", "--", "*.md"))) | untracked
    files = sorted(f for f in listed if os.path.isfile(os.path.join(root, f)) and not os.path.islink(os.path.join(root, f)))
    added = {} if base is None else added_lines(root, base, files, untracked)
    findings, targets, mentions, total = [], [], [], 0
    for source in files:
        with open(os.path.join(root, source), encoding="utf-8", errors="replace", newline="") as handle:
            lines = [line.rstrip("\r") for line in handle.read().split("\n")]
        links, named = scan(source, lines, added.get(source, ()))
        mentions += [(source, *m) for m in named]
        for number, target in links:
            path = local_path(target)
            if path is None:
                continue
            total += 1
            rel, why = resolve(root, source, path)
            if why:
                findings.append((source, number, target, why))
            else:
                targets.append((source, number, target, rel))
    hidden = ignored(root, {t[3] for t in targets if t[3] != "."} | {m[3] + "/" for m in mentions})
    for source, number, target, rel in targets:
        if rel in hidden:
            findings.append((source, number, target, "git ignores this path"))
        elif not os.path.exists(os.path.join(root, rel)):
            findings.append((source, number, target, "no such file"))
    for source, number, path, top in mentions:
        if top + "/" in hidden:
            findings.append((source, number, path, f"git ignores {top}/: a reader of a clone does not have it (say git-ignored or local on the line)"))
    counts = f"{len(files)} files, {total} links"
    if base is not None:
        counts += f", {sum(len(added.get(f, ())) for f in files if f not in untracked)} added lines"
        counts += f", {len(untracked)} new files" if untracked else ""
    return sorted(findings), counts


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", default=".")
    parser.add_argument("--base")
    args = parser.parse_args(argv)
    try:
        root = os.fsdecode(git(args.root, "rev-parse", "--show-toplevel")).rstrip("\n")
        findings, counts = check(root, args.base)
    except (CannotCheck, OSError) as error:
        print(f"links: cannot check: {error}")
        return 2
    for source, number, target, why in findings:
        # A name or a target with control characters is shown escaped, never written raw to the terminal.
        shown = [s if s.isprintable() else repr(s) for s in (source, target)]
        print(f"{shown[0]}:{number}: {shown[1]}: {why}")
    print(counts + (f", {len(findings)} findings" if findings else ""))
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())
