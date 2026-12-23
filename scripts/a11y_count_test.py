"""Self-test of scripts/a11y-count.py against a fake tree. No gi module, no bus, no real program. The fake node refuses every attribute
that the walker is not allowed to use (actions, focus, text, value), so a walker that clicks or reads text fails here."""
import argparse
import tempfile
import os

ALLOWED = {"role", "name", "showing", "box", "children"}


class Fake:
    def __init__(self, role, name="", box=(0, 0, 10, 10), showing=True, kids=(), boom=False, secret_name=False):
        self.__dict__.update(_role=role, _name=name, _box=box, _showing=showing, _kids=list(kids), _boom=boom, _secret=secret_name)

    def __getattr__(self, k):
        raise AssertionError(f"the walker used {k}: only {sorted(ALLOWED)} are allowed")

    role = property(lambda s: s._role)

    @property
    def name(self):
        if self._secret:
            raise AssertionError("the name of a password field was read")
        return self._name

    showing = property(lambda s: s._showing)
    box = property(lambda s: s._box)

    def children(self):
        if self._boom:
            raise RuntimeError("the program went away")
        return iter(self._kids)


def check(c, m):
    if not c:
        raise AssertionError(m)


def self_test(M):
    tree = Fake("application", kids=[
        Fake("frame", kids=[
            Fake("push-button", "Save"),
            Fake("push-button", ""),                                  # no name
            Fake("push-button", "Hidden", showing=False),             # named, no box
            Fake("push-button", "Zero", box=(0, 0, 0, 0)),            # named, empty box
            Fake("entry", "Search", box=(5, 5, 100, 20)),
            Fake("password-text", "Password", secret_name=True),      # counted by role, name never read
            Fake("label", "Just text"),                               # not interactive
            Fake("panel", boom=True),                                 # a node that fails
        ])])
    r = M.walk(tree, 1000, 10, 5)
    pb, en, pw = r["roles"]["push-button"], r["roles"]["entry"], r["roles"]["password-text"]
    check((pb["total"], pb["named"], pb["boxed"], pb["both"]) == (4, 3, 2, 1), f"push buttons {dict(pb)}")
    check((en["total"], en["both"]) == (1, 1) and pw["total"] == 1 and pw["named"] == 0, "entry, password by role only")
    check("label" not in r["roles"] and r["errors"] == 1 and r["nodes"] == 10 and not r["truncated"], f"walk {r}")
    # limits: a node cap, a depth cap, a time cap each mark the result cut off
    deep = Fake("frame")
    for _ in range(50):
        deep = Fake("frame", kids=[deep, Fake("push-button", "x")])
    check(M.walk(deep, 10, 100, 5)["truncated"], "node cap")
    check(M.walk(deep, 1000, 5, 5)["truncated"], "depth cap")
    ticks = iter(range(0, 1000, 10))
    check(M.walk(deep, 1000, 100, 25, now=lambda: next(ticks))["truncated"], "time cap")
    # programs matched by a part of the name, missing ones named, the table has counts and no names
    args = argparse.Namespace(max_nodes=1000, max_depth=10, seconds=5)
    results, missing = M.run([("Konsole", tree), ("brave-browser", tree), ("Brave Origin", tree)], ["konsole", "brave", "signal"], args)
    check([a for a, _ in results] == ["konsole", "brave"] and missing == ["signal"], "match and missing")
    check(dict(results[1][1]["roles"]["push-button"])["total"] == 8, "two windows of one program are added")
    text = M.table(results, missing)
    for secret in ("Save", "Search", "Password", "Just text"):
        check(secret not in text, f"{secret} must not be in the output")
    check("| konsole | 10 |" in text and "Not on the accessibility bus: `signal`" in text and "Only 10 nodes" in text, "table: " + text)
    # the module-missing path says what to install and returns 2 without installing anything
    import sys
    real = sys.modules.get("gi")
    sys.modules["gi"] = None
    try:
        with tempfile.TemporaryDirectory(prefix="kagent-h-a11y-") as d:
            code = M.main(["--apps", "konsole", "--out", os.path.join(d, "x.md")])
            check(code == 2 and not os.listdir(d), "module missing: exit 2, nothing written")
    finally:
        if real is None:
            sys.modules.pop("gi", None)
        else:
            sys.modules["gi"] = real
    print("self-test ok")
    return 0
