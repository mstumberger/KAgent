#!/usr/bin/env python3
"""The form rules that can be read from the files (ui-settings.md section 27). No browser and no daemon: it reads web/src/settings/.

It fails on: `var(--line` or `var(--ink-faint`, a hex colour or a numeric `rgba(` in CSS; `style={{` in TSX (except the percentage width of a
progress bar and a CSS custom property); `type="password"`, `"number"` or `"time"` outside form/; an `onBlur` that saves.
The files that still break a rule stand in scripts/settings-rules-known.txt, one `path rule` per line. That list only shrinks: an entry that is
no longer needed fails too."""
import pathlib, re, sys

ROOT = pathlib.Path("web/src/settings")
KNOWN = pathlib.Path("scripts/settings-rules-known.txt")


def blur_saves(text):
    """Whether any `onBlur={...}` of the file calls something that saves."""
    for m in re.finditer(r"onBlur=\{", text):
        depth, i = 1, m.end()
        while i < len(text) and depth:
            depth += {"{": 1, "}": -1}.get(text[i], 0)
            i += 1
        if re.search(r"save|commit|put\(|actions\.\w+\(", text[m.end() : i - 1], re.I):
            return True
    return False


def inline_style(text):
    """`style={{` that is neither a percentage width nor only custom properties."""
    bar = r"""\s*width:\s*(`\$\{[^`]*\}%`|pct\([^()]*\))\s*\}\}"""
    return any(not re.match(bar, text[m.end() :]) and not re.match(r"""\s*["']--""", text[m.end() :]) for m in re.finditer(r"style=\{\{", text))


CSS_RULES = {
    "css-line": lambda t: "var(--line" in t,
    "css-ink-faint": lambda t: "var(--ink-faint" in t,
    "css-hex": lambda t: bool(re.search(r"#[0-9a-fA-F]{3,8}\b", t)),
    "css-rgba": lambda t: bool(re.search(r"rgba?\(\s*[0-9]", t)),
}
TSX_RULES = {
    "tsx-style": inline_style,
    "tsx-input-type": lambda t: bool(re.search(r"""type=(\{[^}\n]*)?["'](password|number|time)["']""", t)),
    "tsx-blur-save": blur_saves,
}


def strip_comments(text):
    return re.sub(r"/\*.*?\*/", "", text, flags=re.S)


def broken(path, text):
    """The rules `text`, the content of `path` (relative to the settings folder), breaks."""
    if path.endswith(".css"):
        return {name for name, test in CSS_RULES.items() if test(strip_comments(text))}
    if path.endswith(".tsx"):
        return {name for name, test in TSX_RULES.items() if test(text) and not (name == "tsx-input-type" and path.startswith("form/"))}
    return set()


def read_known(text):
    return {tuple(line.split()) for line in text.splitlines() if line.strip() and not line.startswith("#")}


# Each rule on a sample that breaks it and one that does not: (file name, content, the rules it breaks).
SAMPLES = [
    ("a.css", "a { border: 1px solid var(--line, gray); }", {"css-line"}),
    ("a.css", "a { color: var(--ink-faint, var(--ink)); }", {"css-ink-faint"}),
    ("a.css", "a { color: #d33; }", {"css-hex"}),
    ("a.css", "a { background: rgba(0, 0, 0, 0.6); }", {"css-rgba"}),
    ("a.css", "/* #fff and rgba(1, 2, 3, 1) in a comment */ a { border: 1px solid rgba(var(--ice-rgb), 0.4); color: var(--rim); }", set()),
    ("a.tsx", '<input style={{ width: 90 }} />', {"tsx-style"}),
    ("a.tsx", "<span style={{ width: `${pct}%` }} />", set()),
    ("a.tsx", "<span style={{ width: pct(value) }} />", set()),
    ("a.tsx", 'style={{ "--dd-space": `${n}px` } as CSSProperties}', set()),
    ("a.tsx", '<input type="number" />', {"tsx-input-type"}),
    ("a.tsx", 'type={show ? "text" : "password"}', {"tsx-input-type"}),
    ("form/TimeField.tsx", '<input type="time" />', set()),
    ("a.tsx", "<input onBlur={() => dirty && put({ a })} />", {"tsx-blur-save"}),
    ("a.tsx", "<input onBlur={commit} />", {"tsx-blur-save"}),
    ("a.tsx", '<button onBlur={() => setArmed("")} />', set()),
]


def main():
    results = {f"rule sample {n}: {content[:50]}": broken(path, content) == want for n, (path, content, want) in enumerate(SAMPLES, 1)}
    found = set()
    for file in sorted(ROOT.rglob("*")):
        if file.suffix in (".css", ".tsx"):
            rel = file.relative_to(ROOT).as_posix()
            found |= {(rel, rule) for rule in broken(rel, file.read_text())}
    known = read_known(KNOWN.read_text())
    new, stale = sorted(found - known), sorted(known - found)
    for path, rule in new:
        print(f"   {ROOT}/{path} breaks {rule} (ui-settings.md section 27): fix the file, the list does not grow")
    for path, rule in stale:
        print(f"   {KNOWN}: '{path} {rule}' is no longer needed: delete the line")
    results["no file breaks a rule that the list does not name"] = not new
    results["every entry of the list is still needed"] = not stale
    bad = [k for k, v in results.items() if not v]
    for k, v in results.items():
        print("PASS" if v else "FAIL", k)
    print(f"WEB {'OK' if not bad else 'FAILED'}: {len(results) - len(bad)}/{len(results)} checks")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
