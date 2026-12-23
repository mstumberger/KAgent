#!/usr/bin/env python3
"""D4: how many interface elements of your programs does the accessibility tree (AT-SPI) name, and with a box? (vision.md; plan D4)

The OWNER runs this by hand, with the programs open, to get numbers before anything is built on them:

    python3 -I scripts/a11y-count.py --list                      # the programs on the accessibility bus (names only)
    python3 -I scripts/a11y-count.py --apps konsole,brave,idea,signal,dolphin --out plans/facts-a11y.md

Per program it walks the tree and counts the elements a person can use (buttons, fields, menu items, links, tabs, list items ...) by role:
how many have a name, how many have a box on screen (showing, width and height above 0), how many have both. Nothing is clicked, typed,
focused or changed: it only reads names, states and boxes. The text of a field and its value are never read; a password field is counted by
its role only (its name is not read). No name or text is written to the output, only counts. The program must have accessibility turned
on by you (Qt: QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1; Chromium/Brave: chrome://accessibility, Native accessibility API support, or
--force-renderer-accessibility; Electron such as Signal: the same flag; IntelliJ: it follows the desktop setting): the script changes none of this.
Default programs (the owner's list of 2026-12-04): konsole, brave, idea (IntelliJ), signal, dolphin. Needs the Python module `gi` with
the typelib Atspi-2.0 (Debian/Ubuntu: python3-gi gir1.2-atspi-2.0; Fedora: python3-gobject at-spi2-core; Arch: python-gobject at-spi2-core);
if it is missing the script says what to install and installs nothing. Exit 0 ok, 2 usage or module missing. `--self-test` needs no module.
"""
import argparse
import importlib.util
import os
import sys
import time
from collections import Counter, deque

INTERACTIVE = {"push-button", "toggle-button", "check-box", "radio-button", "menu-item", "check-menu-item", "radio-menu-item", "entry",
               "text", "password-text", "combo-box", "link", "list-item", "page-tab", "slider", "spin-button", "tree-item", "terminal"}
SECRET_ROLES = {"password-text"}
DEFAULT_APPS = "konsole,brave,idea,signal,dolphin"
INSTALL = ("module missing: install python3-gi and gir1.2-atspi-2.0 (Debian/Ubuntu), python3-gobject and at-spi2-core (Fedora), "
           "python-gobject and at-spi2-core (Arch); nothing was installed")


class AtspiNode:
    """The ONLY calls made on the live tree: counts, children, role, name, states, extents. No action, no focus, no text, no value."""

    def __init__(self, acc, A):
        self.acc, self.A = acc, A

    @property
    def role(self):
        try:
            return self.acc.get_role().value_nick.replace("_", "-")
        except Exception:
            return self.acc.get_role_name().replace(" ", "-")

    @property
    def name(self):
        return self.acc.get_name() or ""

    @property
    def showing(self):
        return self.acc.get_state_set().contains(self.A.StateType.SHOWING)

    @property
    def box(self):
        comp = self.acc.get_component_iface()
        if comp is None:
            return None
        r = comp.get_extents(self.A.CoordType.SCREEN)
        return (r.x, r.y, r.width, r.height)

    def children(self):
        n = self.acc.get_child_count()
        for i in range(min(n, 5000)):
            c = self.acc.get_child_at_index(i)
            if c is not None:
                yield AtspiNode(c, self.A)


def walk(root, max_nodes, max_depth, seconds, now=time.monotonic):
    """Breadth-first; {'nodes', 'depth', 'truncated', 'errors', 'roles': {role: Counter(total, named, boxed, both)}}."""
    res = {"nodes": 0, "depth": 0, "truncated": False, "errors": 0, "roles": {}}
    end = now() + seconds
    todo = deque([(root, 0)])
    while todo:
        node, depth = todo.popleft()
        if res["nodes"] >= max_nodes or now() > end:
            res["truncated"] = True
            break
        res["nodes"] += 1
        res["depth"] = max(res["depth"], depth)
        try:
            role = node.role
            if role in INTERACTIVE:
                named = role not in SECRET_ROLES and bool(node.name.strip())
                box = node.box
                boxed = bool(node.showing and box and box[2] > 0 and box[3] > 0)
                c = res["roles"].setdefault(role, Counter())
                c["total"] += 1
                c["named"] += named
                c["boxed"] += boxed
                c["both"] += named and boxed
            if depth < max_depth:
                todo.extend((c, depth + 1) for c in node.children())
            else:
                res["truncated"] = True
        except Exception:
            res["errors"] += 1
    return res


def pct(a, b):
    return f"{100.0 * a / b:.0f}%" if b else "-"


def table(results, missing):
    out = ["# Interface elements through the accessibility tree (scripts/a11y-count.py)", "",
           f"Run {time.strftime('%Y-%m-%d %H:%M:%S')}. Counts only: no name, text or value is written here. Nothing was clicked, typed or focused.", "",
           "| program | nodes | elements | named | with box | named and box | errors | cut off |", "|---|---|---|---|---|---|---|---|"]
    for app, r in results:
        t = sum(c["total"] for c in r["roles"].values())
        n, b, both = (sum(c[k] for c in r["roles"].values()) for k in ("named", "boxed", "both"))
        out.append(f"| {app} | {r['nodes']} | {t} | {n} ({pct(n, t)}) | {b} ({pct(b, t)}) | {both} ({pct(both, t)}) | {r['errors']} | {'yes' if r['truncated'] else 'no'} |")
    for app, r in results:
        out += ["", f"## {app} by role", "", "| role | total | named | with box | named and box |", "|---|---|---|---|---|"]
        for role, c in sorted(r["roles"].items(), key=lambda kv: -kv[1]["total"]):
            out.append(f"| {role} | {c['total']} | {c['named']} | {c['boxed']} | {c['both']} |")
        if r["nodes"] < 30:
            out.append(f"\nOnly {r['nodes']} nodes: the program probably has accessibility off (see the header of the script); the script does not turn it on.")
    for m in missing:
        out.append(f"\nNot on the accessibility bus: `{m}` (not running, or accessibility is off for it).")
    return "\n".join(out) + "\n"


def run(desktop_apps, wanted, args):
    """desktop_apps: [(name, node)]; wanted: lower case substrings. One result per wanted program."""
    results, missing = [], []
    for w in wanted:
        hit = [(n, node) for n, node in desktop_apps if w in n.lower()]
        if not hit:
            missing.append(w)
            continue
        merged = {"nodes": 0, "depth": 0, "truncated": False, "errors": 0, "roles": {}}
        for _, node in hit:
            r = walk(node, args.max_nodes, args.max_depth, args.seconds)
            merged["nodes"] += r["nodes"]
            merged["depth"] = max(merged["depth"], r["depth"])
            merged["truncated"] |= r["truncated"]
            merged["errors"] += r["errors"]
            for role, c in r["roles"].items():
                merged["roles"].setdefault(role, Counter()).update(c)
        results.append((w, merged))
    return results, missing


def live_apps():
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi
    Atspi.init()
    if hasattr(Atspi, "set_timeout"):
        Atspi.set_timeout(800, 800)
    desk = Atspi.get_desktop(0)
    apps = []
    for i in range(desk.get_child_count()):
        a = desk.get_child_at_index(i)
        if a is not None:
            apps.append(((a.get_name() or "").strip(), AtspiNode(a, Atspi)))
    return apps


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--apps", default=DEFAULT_APPS, help="comma separated, matched as lower case parts of the program's name")
    ap.add_argument("--list", action="store_true", help="print the names of the programs on the bus and stop")
    ap.add_argument("--out", default="plans/facts-a11y.md")
    ap.add_argument("--max-nodes", type=int, default=50000)
    ap.add_argument("--max-depth", type=int, default=60)
    ap.add_argument("--seconds", type=float, default=60.0, help="time limit per program")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args(argv)
    if a.self_test:
        spec = importlib.util.spec_from_file_location("a11y_count_test", os.path.join(os.path.dirname(os.path.abspath(__file__)), "a11y_count_test.py"))
        t = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(t)
        return t.self_test(sys.modules[__name__])
    try:
        apps = live_apps()
    except (ImportError, ValueError) as e:
        print(f"{INSTALL} ({type(e).__name__}: {e})", file=sys.stderr)
        return 2
    except Exception as e:
        print(f"the accessibility bus could not be read: {type(e).__name__}: {e}", file=sys.stderr)
        return 2
    if a.list:
        print("\n".join(sorted({n for n, _ in apps if n})))
        return 0
    wanted = [w.strip().lower() for w in a.apps.split(",") if w.strip()]
    if not wanted or a.max_nodes < 1 or a.max_depth < 1 or a.seconds <= 0:
        print("--apps, --max-nodes, --max-depth and --seconds need sensible values", file=sys.stderr)
        return 2
    results, missing = run(apps, wanted, a)
    text = table(results, missing)
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    with open(a.out, "w", encoding="utf-8") as f:
        f.write(text)
    print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
