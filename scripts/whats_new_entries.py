"""The entry files of "what is new" (docs/specs/whats-new.md sections 2 and 8): load, validate, render, check.

    docs/whats-new/<version>/version.json   {version, summaries: [{area, text}], lines: [{area, text, notTried}]}
    docs/whats-new/<version>/<id>.json      {area, title, text, steps, pictures, notTried}   (the id is the file name)

Renders docs/whats-new/list.json (what the daemon embeds), docs/WHATS-NEW.md and skills/whats-new/SKILL.md from those files only: no history,
no clock, no network, no model. The text is repository text and still DATA: `hostile()` refuses what could become markup, a link or a widget.
"""
import json
import os
import re
import subprocess

# What the owner sees as areas, in this order. The daemon holds the same names (`AREAS` of crates/kagentd/src/whats_new/mod.rs): change both. A prefix of a commit subject belongs to one of them (used by --draft).
AREAS = {
    "Voice": ["Voice", "Pipeline voice", "Voice providers", "Voice confirm", "Live test"],
    "Chat and conversations": [
        "Chat", "Agent", "Agent loop", "Agent core", "Loop", "Context", "Prompt", "Conversations", "Sessions", "Fork",
        "Plan", "Tools", "Tool groups", "Message tool", "Usage tool", "Package tool", "search_files", "Search", "Images",
        "Vision", "Import", "Artifacts", "Markdown", "Skill", "Skills", "Code graph", "Memory", "Projects",
    ],
    "Models and providers": [
        "Providers", "Models", "Chooser", "Picker", "Routes", "Usage", "Spend", "Local models", "Training", "Fallback",
        "Comparisons", "Media", "OCR",
    ],
    "Tickets and the desk": [
        "Tickets", "Tickets view", "Board", "Self queue", "Self builds", "Review", "Findings", "Outcomes",
        "Runs view and desk", "Scorecards",
    ],
    "Workflows and coding agents": [
        "Workflows", "Workflow", "Coders", "Coding agents", "Agents", "Subagents", "Steering", "Team", "Runs",
        "Work panel", "Tasks", "Diff",
    ],
    "Window and look": [
        "Window", "UI", "Sidebar", "Panes", "Title bar", "Theme", "Styles", "Layout", "Icons", "Brand", "Appearance",
        "Main window", "Widget", "Page", "Performance", "Perf", "The old app shell is removed", "Reader", "Web",
        "Notices",
    ],
    "Settings and safety": [
        "Settings", "Settings and tickets", "Settings and runs", "Settings and kagent mcp", "Settings tool",
        "Permissions", "Sandbox", "Rules", "Shell", "Helper", "Stores",
    ],
    "The machine": ["Health", "Disk", "Footprint", "System", "Platform", "Daemon", "Screen watch", "Screen"],
    "Network": ["Network guard"],
    "Time, calendar and markets": ["Calendar", "Time tracker", "Tracker", "Markets", "Morning report"],
    "Other programs": ["Telegram", "Extension", "Capture", "MCP client", "MCP", "kagent mcp", "Browser"],
}
OTHER = "More"
ORDER = list(AREAS) + [OTHER]
AREA_OF = {prefix: area for area, prefixes in AREAS.items() for prefix in prefixes}
# Subjects of this kind are about the repository, not about what KAgent can do.
SKIPPED_PREFIXES = {
    "Docs", "Spec", "Specs", "Tests", "Web tests", "TODO", "Milestone", "Merge fixes", "Chooser test", "Build", "Licence",
    "Core", "S40",
}
# The branch rule (docs/specs/whats-new.md section 8) knows this repository's own subjects: a prefix that is never a feature for the owner, and a
# rest that is about the documents or the tests alone ("spec", "TODO and milestone", "tests and docs after the second review").
BRANCH_SKIPPED_PREFIXES = SKIPPED_PREFIXES | {"Gate", "Review", "Hygiene"}
NOT_A_FEATURE_REST = re.compile(r"^(?:spec(?:s| corrections)?|docs?|tests?|todo|milestone)\b", re.I)
NOT_TRIED = "not tried for real yet"

# Text refused in the three places (the generator, the daemon's `whats_new::refusal`, the page's `isPlain`); scripts/fixtures/whats-new-hostile.json is
# walked by a test of each, so the three cannot drift. Control characters (C0, DEL, C1) and format characters (zero width, bidi, soft hyphen,
# line and paragraph separators) as code point ranges, the same table everywhere.
REFUSED_RANGES = [
    (0x00, 0x1F), (0x7F, 0x9F), (0xAD, 0xAD), (0x600, 0x605), (0x61C, 0x61C), (0x6DD, 0x6DD), (0x70F, 0x70F), (0x180E, 0x180E),
    (0x200B, 0x200F), (0x2028, 0x202E), (0x2060, 0x206F), (0xFEFF, 0xFEFF), (0xFFF9, 0xFFFB), (0xE0000, 0xE007F),
]

HASH = re.compile(r"\b(?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])[0-9a-f]{7,40}\b")
FILE = re.compile(r"\b[\w.-]+\.(?:rs|py|md|json|ts|tsx|js|yaml|yml|toml|sh|css|html|txt|lock|png|pptx|docx|service)\b")
PATH = re.compile(r"(?:^|[\s(])(?:docs|crates|web|scripts|src|skills|plans|config|app|window|extension)/[\w./-]+|[\w-]+/[\w-]*[._\d][\w./-]*")
BRANCH = re.compile(r"\b(?:v\d{3}/\S+|origin/\S+|kagent/\S+|self/\S+|master)\b")
CODE = re.compile(r"\b[A-Z]\d{1,2}\b|\bSection \d|\bsection \d|\b[a-z]+_[a-z_]+\b|\b[a-z]{2,}[A-Z][a-z]+\b")
# A subject about the tests or the repository, not about what KAgent does.
INTERNAL = re.compile(r"\b(?:tests?|fixtures?|lints?|clippy|flaky|refactor|only the tests use)\b|^fix(?:es)?\b", re.I)

LIST_PATH = "docs/whats-new/list.json"
MD_PATH = "docs/WHATS-NEW.md"
SKILL_PATH = "skills/whats-new/SKILL.md"
PICTURES = "web/public/whats-new"
ENTRY_DIR = "docs/whats-new"
MAX_TITLE, MAX_TEXT, MAX_STEP, MAX_LINE, MAX_NO_ENTRY = 60, 300, 120, 400, 200
NO_ENTRY = "no-entry"
MAX_PICTURES, MAX_PICTURE_BYTES, MAX_FOLDER_BYTES = 60, 110 * 1024, 2_000_000
FEATURE_KEYS = ("id", "area", "title", "text", "steps", "pictures", "notTried")
ID = re.compile(r"^[a-z0-9-]{1,48}$")
PICTURE = re.compile(r"^[a-z0-9-]{1,64}$")
VERSION = re.compile(r"^v(\d+)\.(\d+)\.(\d+)$")
RUN = "run python3 scripts/whats-new.py and commit"


class Failure(Exception):
    pass


def git(repo, *args):
    done = subprocess.run(["git", "-C", repo, *args], capture_output=True, text=True)
    if done.returncode != 0:
        raise Failure(f"git {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout


def offenders(text):
    """What a plain sentence must not hold: a hash, a file, a path, a branch or a stage code."""
    return [m.group(0).strip() for rx in (HASH, FILE, PATH, BRANCH, CODE) for m in rx.finditer(text)]


def hostile(text):
    """Why a string of an entry is refused (it could become markup, a link, a widget or a hidden character), or None."""
    if not isinstance(text, str) or not text.strip():
        return "it is empty or not a string"
    for bad, why in (("`", "a backtick"), ("<", "a '<'"), ("![", "an image"), ("](", "a link"), ("\u2014", "an em dash")):
        if bad in text:
            return f"it holds {why}"
    if "http" in text.lower():
        return "it holds a remote address ('http')"
    if text.startswith("::"):
        return "it starts with '::' (a widget directive)"
    if any(lo <= ord(c) <= hi for c in text for lo, hi in REFUSED_RANGES):
        return "it holds a control or invisible character or a line break"
    found = offenders(text)
    if found:
        return f"it holds {found[0]!r} (a file, path, hash, branch or code in a plain sentence)"
    return None


def _strings(where, value, limit):
    why = hostile(value)
    if why:
        raise Failure(f"{where}: {why}")
    if len(value) > limit:
        raise Failure(f"{where}: {len(value)} characters, at most {limit}")


def _keys(where, data, keys):
    if not isinstance(data, dict):
        raise Failure(f"{where}: an object is expected")
    unknown, missing = sorted(set(data) - set(keys)), sorted(set(keys) - set(data))
    if unknown or missing:
        raise Failure(f"{where}: unknown keys {unknown}, missing keys {missing}")


def _read(path):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError) as e:
        raise Failure(f"{path}: {e}")


def _area(where, area):
    if area not in ORDER:
        raise Failure(f"{where}: area '{area}' is not one of {ORDER}")


def _line(where, line):
    _keys(where, line, ("area", "text", "notTried"))
    _area(where, line["area"])
    _strings(f"{where} text", line["text"], MAX_LINE)
    if not line["text"].endswith((".", "!", "?")) or not isinstance(line["notTried"], bool):
        raise Failure(f"{where}: a line ends with a full stop and notTried is true or false")


def _feature(where, fid, data):
    if not ID.match(fid) or fid == "version":
        raise Failure(f"{where}: the file name '{fid}' is not a valid id (a-z, 0-9 and '-', at most 48, not 'version')")
    _keys(where, data, ("area", "title", "text", "steps", "pictures", "notTried"))
    _area(where, data["area"])
    _strings(f"{where} title", data["title"], MAX_TITLE)
    _strings(f"{where} text", data["text"], MAX_TEXT)
    if not isinstance(data["notTried"], bool):
        raise Failure(f"{where}: notTried is true or false")
    steps, pics = data["steps"], data["pictures"]
    if not isinstance(steps, list) or not 1 <= len(steps) <= 6:
        raise Failure(f"{where}: 1 to 6 steps")
    for i, s in enumerate(steps):
        _strings(f"{where} step {i + 1}", s, MAX_STEP)
    if not isinstance(pics, list) or len(pics) > 3:
        raise Failure(f"{where}: 0 to 3 pictures")
    for p in pics:
        if not isinstance(p, str) or not PICTURE.match(p) or not p.startswith(fid):
            raise Failure(f"{where}: picture {p!r} is not a name of a-z, 0-9 and '-' that starts with the id '{fid}'")


def no_entry(folder, where):
    """{name: sentence} of the files `no-entry/<name>.txt` of a version folder: why a branch adds nothing a user sees. The list ignores them."""
    out = {}
    base = os.path.join(folder, NO_ENTRY)
    if not os.path.isdir(base):
        return out
    for f in sorted(os.listdir(base)):
        full = f"{where}/{NO_ENTRY}/{f}"
        if not re.fullmatch(r"[a-z0-9-]{1,64}\.txt", f):
            raise Failure(f"{full}: a name of a-z, 0-9 and '-' with .txt")
        text = open(os.path.join(base, f), encoding="utf-8").read()
        if text.endswith("\n"):
            text = text[:-1]
        _strings(full, text, MAX_NO_ENTRY)
        out[f[:-4]] = text
    return out


def load(root):
    """[{version, summaries, features, lines}] newest first; raises Failure with the file and the reason."""
    base = os.path.join(root, ENTRY_DIR)
    versions = []
    for name in sorted(os.listdir(base)):
        folder = os.path.join(base, name)
        if not os.path.isdir(folder):
            continue
        m = VERSION.match(name)
        if not m:
            raise Failure(f"{ENTRY_DIR}/{name}: a folder is named like v0.0.3")
        meta = _read(os.path.join(folder, "version.json"))
        where = f"{ENTRY_DIR}/{name}/version.json"
        _keys(where, meta, ("version", "summaries", "lines"))
        if meta["version"] != name:
            raise Failure(f"{where}: version '{meta['version']}' is not the folder name '{name}'")
        if not isinstance(meta["summaries"], list) or not isinstance(meta["lines"], list):
            raise Failure(f"{where}: summaries and lines are lists")
        seen = set()
        for i, s in enumerate(meta["summaries"]):
            _keys(f"{where} summary {i + 1}", s, ("area", "text"))
            _area(f"{where} summary {i + 1}", s["area"])
            _strings(f"{where} summary {i + 1}", s["text"], MAX_LINE)
            if s["area"] in seen:
                raise Failure(f"{where}: two summaries for '{s['area']}'")
            seen.add(s["area"])
        for i, line in enumerate(meta["lines"]):
            _line(f"{where} line {i + 1}", line)
        features = []
        no_entry(folder, where=f"{ENTRY_DIR}/{name}")
        for f in sorted(os.listdir(folder)):
            if f == "version.json" or f == NO_ENTRY:
                continue
            if not f.endswith(".json"):
                raise Failure(f"{ENTRY_DIR}/{name}/{f}: only entry files (.json) belong here")
            fid = f[:-5]
            data = _read(os.path.join(folder, f))
            _feature(f"{ENTRY_DIR}/{name}/{f}", fid, data)
            features.append({k: (fid if k == "id" else data[k]) for k in FEATURE_KEYS})
        features.sort(key=lambda x: (ORDER.index(x["area"]), x["id"]))
        meta["summaries"].sort(key=lambda x: ORDER.index(x["area"]))
        versions.append({"version": name, "summaries": meta["summaries"], "features": features, "lines": meta["lines"]})
    if not versions:
        raise Failure(f"{ENTRY_DIR}: no version folder")
    versions.sort(key=lambda v: tuple(int(x) for x in VERSION.match(v["version"]).groups()), reverse=True)
    return versions


def pictures_check(root, versions):
    """Every named picture exists, none is left unnamed, and the budget holds. Returns (count, bytes)."""
    folder = os.path.join(root, PICTURES)
    named = {}
    for v in versions:
        for f in v["features"]:
            for p in f["pictures"]:
                if p in named:
                    raise Failure(f"picture '{p}' is named by '{named[p]}' and '{f['id']}'")
                named[p] = f["id"]
    present = {n[:-4]: os.path.getsize(os.path.join(folder, n)) for n in os.listdir(folder) if os.path.isfile(os.path.join(folder, n))} if os.path.isdir(folder) else {}
    stray = [n for n in os.listdir(folder) if not n.endswith(".png") or not PICTURE.match(n[:-4])] if os.path.isdir(folder) else []
    if stray:
        raise Failure(f"{PICTURES}: not a picture of the set: {sorted(stray)}")
    missing = sorted(set(named) - set(present))
    if missing:
        raise Failure(f"{PICTURES}: missing {missing}")
    loose = sorted(set(present) - set(named))
    if loose:
        raise Failure(f"{PICTURES}: no entry names {loose}")
    big = [f"{n} ({s} bytes)" for n, s in sorted(present.items()) if s > MAX_PICTURE_BYTES]
    if big or len(present) > MAX_PICTURES or sum(present.values()) > MAX_FOLDER_BYTES:
        raise Failure(f"{PICTURES}: over budget (at most {MAX_PICTURES} pictures, {MAX_PICTURE_BYTES} bytes each, {MAX_FOLDER_BYTES} in all): {len(present)} pictures, {sum(present.values())} bytes {big}")
    return len(present), sum(present.values())


def by_area(version):
    """The entries of the newest version by area: (text, not_tried), features first (by id), then the lines."""
    out = {a: [] for a in ORDER}
    for f in version["features"]:
        body = f["text"]
        first = body.split(" ", 1)[0]
        if first[:1].isupper() and (len(first) == 1 or first[1:].islower()):  # follows a colon: "A page" reads "a page"; "KAgent" and "SSH" stay
            body = body[:1].lower() + body[1:]
        text = f"{f['title']}: {body}"
        out[f["area"]].append((text if text.endswith((".", "!", "?")) else text + ".", f["notTried"]))
    for line in version["lines"]:
        out[line["area"]].append((line["text"], line["notTried"]))
    return out


def render(by_area_, version, summary):
    lines = [
        "# What is new in KAgent",
        "",
        f"This list is for KAgent {version}: what was added since the last version on the main line, area by area, newest first.",
        f'A line that ends with "{NOT_TRIED}" was built and tested against stand-ins only, not on your own machine or accounts.',
        "",
    ]
    for area in ORDER:
        entries = by_area_[area]
        if not entries:
            continue
        lines += [f"## {area}", ""]
        if summary.get(area):
            lines += [summary[area].strip(), ""]
        lines += [f"- {text[:-1]} ({NOT_TRIED})." if nt and NOT_TRIED not in text else f"- {text}" for text, nt in entries]
        lines.append("")
    return "\n".join(lines).rstrip("\n") + "\n"


def skill(by_area_, version, text):
    areas = ", ".join(a.lower() for a in ORDER if by_area_[a])
    description = (
        f"what is new in KAgent {version} and what it can do now (kaj je novega, kaj zmore). Answer such questions from this list, never from a web search. Areas: {areas}"
    )
    rules = (
        f"This is the whole list of what is new in KAgent {version}. Answer from it only: say that you speak of KAgent {version}, "
        "pick the lines that fit the question, and give them in the owner's language, short. "
        'Something that is not in the list is "not in my list". A line that ends with "not tried for real yet" is said with that. '
        "Do not search the web for this and do not add from memory.\n\n"
    )
    return f"---\nname: whats-new\ndescription: {description}\n---\n{rules}{text}"


def files(root):
    """({path: content} of the three generated files, (picture count, bytes)) from the entries of the tree."""
    versions = load(root)
    stats = pictures_check(root, versions)
    newest = versions[0]
    summary = {s["area"]: s["text"] for s in newest["summaries"]}
    text = render(by_area(newest), newest["version"], summary)
    doc = {"installed": newest["version"], "versions": versions}
    return {
        LIST_PATH: json.dumps(doc, ensure_ascii=False, indent=1) + "\n",
        MD_PATH: text,
        SKILL_PATH: skill(by_area(newest), newest["version"], text),
    }, stats


def write(root):
    made, stats = files(root)
    for path, content in made.items():
        full = os.path.join(root, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w", encoding="utf-8") as f:
            f.write(content)
    return stats


def is_feature(subject):
    """Whether a commit subject of this repository is a feature for the owner. A fix is NOT told apart by its words (this repository writes
    them in no one form): a branch of fixes says so with a file in no-entry/ (section 8)."""
    if subject.startswith("Revert "):
        return False
    prefix, sep, rest = subject.partition(": ")
    if not sep or prefix in BRANCH_SKIPPED_PREFIXES:
        return False
    return not NOT_A_FEATURE_REST.match(rest.strip())


def fork_point(root, base):
    """The commit the branch left `base` at. Never a moving tip: a failure says what to pass instead."""
    try:
        return git(root, "merge-base", base, "HEAD").strip()
    except Failure as e:
        raise Failure(f"no common ancestor of '{base}' and HEAD (a shallow clone or an unrelated ref?): pass --base with a commit this branch grew from ({e})")


def entry_files(root, since):
    """(entries, no_entry) the branch adds or changes since the fork point, committed or not (untracked included): paths that still exist."""
    names = git(root, "diff", "--name-only", since, "--").splitlines() + git(root, "ls-files", "-o", "--exclude-standard").splitlines()
    names = [n for n in dict.fromkeys(names) if os.path.isfile(os.path.join(root, n))]
    entries = [n for n in names if re.fullmatch(rf"{ENTRY_DIR}/v\d+\.\d+\.\d+/(?!version\.json$)[a-z0-9-]+\.json", n)]
    skips = [n for n in names if re.fullmatch(rf"{ENTRY_DIR}/v\d+\.\d+\.\d+/{NO_ENTRY}/[a-z0-9-]+\.txt", n)]
    return entries, skips


def branch_rule(root, base):
    """(feature subject or None, the no-entry sentences). A feature subject comes back when the branch has one and adds no entry file and no
    no-entry file of its own; the generated files and version.json do not count."""
    since = fork_point(root, base)
    subjects = [s for s in git(root, "log", "--format=%s", f"{since}..HEAD").splitlines() if s.strip()]
    features = [s for s in subjects if is_feature(s)]
    entries, skips = entry_files(root, since)
    sentences = [open(os.path.join(root, n), encoding="utf-8").read().rstrip("\n") for n in skips]
    if not features or entries or sentences:
        return None, sentences if not entries else []
    return features[0], []


def check(root, base):
    """(message) when the tree is fine; raises Failure with what to fix."""
    if not os.path.isdir(os.path.join(root, ENTRY_DIR)):
        return f"no {ENTRY_DIR} in this tree: nothing to check"
    made, (pics, size) = files(root)
    for path, content in made.items():
        full = os.path.join(root, path)
        if not os.path.exists(full) or open(full, encoding="utf-8").read() != content:
            raise Failure(f"{path} is not what the entries make: {RUN}")
    late, sentences = branch_rule(root, base)
    if late:
        raise Failure(f"the branch has a feature ('{late}') and adds no entry file of its own: add {ENTRY_DIR}/<version>/<id>.json, or, when it adds nothing a user sees, "
                      f"{ENTRY_DIR}/<version>/{NO_ENTRY}/<name>.txt with one plain sentence saying why; then {RUN}")
    versions = load(root)
    said = f"; no entry: {' | '.join(sentences)}" if sentences else ""
    return f"{sum(len(v['features']) for v in versions)} entries, {sum(len(v['lines']) for v in versions)} lines, {pics} pictures ({size} bytes){said}"
