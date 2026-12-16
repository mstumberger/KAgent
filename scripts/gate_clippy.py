#!/usr/bin/env python3
"""The clippy step of scripts/gate.sh (docs/specs/factory.md section 11.4): the findings of `cargo clippy --message-format=json`, compared
with scripts/gate-known.txt. Usage: gate_clippy.py <cargo json> <known file> <cargo exit status>

A finding is one line `path<TAB>lint`; the known file has `path<TAB>lint<TAB>reason`, one line per finding (two of one lint in one file are
two lines). Prints what is wrong and exits 1 on a finding that is not known, on a known entry that no longer occurs, and on a cargo that
failed without a finding (a program that does not compile). Prints `N findings, K known` as its last line when it passes."""
import collections, json, sys


def findings(path):
    seen, rendered = {}, {}
    for line in open(path, errors="replace"):
        try:
            m = json.loads(line)
        except ValueError:
            continue
        if m.get("reason") != "compiler-message":
            continue
        msg = m["message"]
        if msg.get("level") not in ("warning", "error") or not msg.get("code"):
            continue
        spans = [s for s in msg.get("spans", []) if s.get("is_primary")] or msg.get("spans", [])
        where = spans[0] if spans else {"file_name": "(no file)", "line_start": 0, "column_start": 0}
        # The lib and its test build report one finding twice: it is one place and one lint.
        place = (where["file_name"], where["line_start"], where["column_start"], msg["code"]["code"])
        seen[place] = (where["file_name"], msg["code"]["code"])
        rendered[place] = msg.get("rendered") or msg["message"]
    return seen, rendered


def known(path):
    out = collections.Counter()
    try:
        for n, line in enumerate(open(path), 1):
            if not line.strip() or line.startswith("#"):
                continue
            parts = line.rstrip("\n").split("\t")
            if len(parts) < 3 or not parts[2].strip():
                print(f"{path}:{n}: an entry is `path<TAB>lint<TAB>reason`, with a reason")
                sys.exit(1)
            out[(parts[0], parts[1])] += 1
    except FileNotFoundError:
        pass
    return out


def main():
    json_path, known_path, status = sys.argv[1], sys.argv[2], int(sys.argv[3])
    seen, rendered = findings(json_path)
    have = collections.Counter(seen.values())
    allowed = known(known_path)
    bad = False
    extra = have - allowed
    if extra:
        bad = True
        shown = collections.Counter()
        for place, key in sorted(seen.items(), key=lambda p: p[0]):
            if shown[key] < extra[key]:
                shown[key] += 1
                print(rendered[place].rstrip())
        print(f"{sum(extra.values())} finding(s) that are not in {known_path}: fix the cause (no allow, no ignore).")
    stale = allowed - have
    if stale:
        bad = True
        for (path, lint), n in sorted(stale.items()):
            print(f"{known_path}: the entry '{path}  {lint}' no longer occurs ({n}): remove it from the file.")
    if status != 0 and not seen:
        bad = True
        print(f"cargo clippy failed with status {status} and no finding: the program does not compile; see its own output above.")
    if bad:
        sys.exit(1)
    print(f"{sum(have.values())} findings, {sum(allowed.values())} known")


main()
