#!/usr/bin/env python3
"""The skin's own tests (brand.md section 8): the stored choice and its default, and the
contrast of the two System Interface token blocks. No network, no root, no browser.

The unit part compiles web/src/skin.ts with the project's own TypeScript compiler (this
Node build has no TypeScript support) and runs the emitted JavaScript; the contrast part
reads web/src/styles/skin.css. Run from the theme worktree root:

    python3 scripts/test-skin.py
"""
import json, os, re, shutil, subprocess, sys, tempfile

ROOT = os.getcwd()
SKIN_TS = os.path.join(ROOT, "web", "src", "skin.ts")
SKIN_CSS = os.path.join(ROOT, "web", "src", "styles", "skin.css")
TSC = os.path.join(ROOT, "web", "node_modules", ".bin", "tsc")

HARNESS = r"""
const out = require(process.argv[2]);
const res = {};
const def = (name, value) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
def("CustomEvent", globalThis.CustomEvent || class { constructor(t, o) { this.type = t; this.detail = o && o.detail; } });
def("localStorage", { getItem: () => null, setItem: () => {} });
res.default = out.readSkin();
def("localStorage", { getItem: () => "kagent", setItem: () => {} });
res.storedKagent = out.readSkin();
def("localStorage", { getItem: () => "bogus", setItem: () => {} });
res.bogus = out.readSkin();
def("localStorage", { getItem: () => { throw new Error("no storage"); }, setItem: () => {} });
res.throwing = out.readSkin();
res.is = [out.isSkin("si"), out.isSkin("kagent"), out.isSkin("x"), out.isSkin(null), out.isSkin(undefined)];
const st = {};
def("localStorage", { getItem: () => null, setItem: (k, v) => { st[k] = String(v); } });
out.storeSkin("kagent");
res.stored = st[out.SKIN_KEY];
let ev = null;
def("window", { dispatchEvent: (e) => { ev = e; return true; } });
out.requestSkin("si");
res.event = ev && ev.type;
res.detail = ev && ev.detail;
def("document", { documentElement: { dataset: { skin: "kagent" } } });
res.appliedKagent = out.readAppliedSkin();
def("document", { documentElement: { dataset: {} } });
res.appliedEmpty = out.readAppliedSkin();
def("document", { documentElement: { dataset: { skin: "x" } } });
res.appliedBogus = out.readAppliedSkin();
console.log(JSON.stringify(res));
"""


def unit():
    out = tempfile.mkdtemp(prefix="kagent-skin-unit-")
    try:
        proc = subprocess.run(
            [TSC, "--ignoreConfig", SKIN_TS, "--outDir", out, "--module", "commonjs",
             "--target", "es2022", "--lib", "es2022,dom", "--skipLibCheck"],
            cwd=os.path.join(ROOT, "web"), capture_output=True, text=True,
        )
        if proc.returncode != 0:
            print(proc.stdout + proc.stderr)
            raise SystemExit("tsc could not compile skin.ts")
        harness = os.path.join(out, "harness.cjs")
        open(harness, "w").write(HARNESS)
        run = subprocess.run(["node", harness, os.path.join(out, "skin.js")], capture_output=True, text=True)
        if run.returncode != 0:
            print(run.stdout + run.stderr)
            raise SystemExit("the skin unit harness failed")
        return json.loads(run.stdout.strip().splitlines()[-1])
    finally:
        shutil.rmtree(out, ignore_errors=True)


def lum(h):
    h = h.strip().lstrip("#")
    if len(h) == 3:
        h = "".join(c + c for c in h)
    r, g, b = (int(h[i:i + 2], 16) / 255 for i in (0, 2, 4))

    def f(c):
        return c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4

    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)


def ratio(a, b):
    hi, lo = sorted((lum(a), lum(b)), reverse=True)
    return (hi + 0.05) / (lo + 0.05)


def block_tokens(css, selector):
    m = re.search(re.escape(selector) + r"\s*\{(.*?)\}", css, re.S)
    if not m:
        raise SystemExit(f"no token block {selector} in skin.css")
    toks = {}
    for name, value in re.findall(r"--([a-z0-9-]+)\s*:\s*([^;]+);", m.group(1)):
        toks[name] = value.strip()
    return toks


def contrast(css):
    pairs = [("ink", "night"), ("ink", "glass"), ("dim", "night"), ("accent-text", "ice")]
    ok = True
    for label, selector in (("si dark", ':root[data-skin="si"]'),
                            ("si light", ':root[data-skin="si"][data-theme="light"]')):
        toks = block_tokens(css, selector)
        for fg, bg in pairs:
            if fg not in toks or bg not in toks:
                print(f"FAIL {label}: missing --{fg} or --{bg}")
                ok = False
                continue
            r = ratio(toks[fg], toks[bg])
            good = r >= 4.5
            print(f"{'PASS' if good else 'FAIL'} {label}: --{fg} on --{bg} is {r:.2f}:1")
            ok = ok and good
    return ok


def main():
    css = open(SKIN_CSS, encoding="utf-8").read()
    r = unit()
    checks = {
        "the default skin is si": r["default"] == "si",
        "a stored kagent is read": r["storedKagent"] == "kagent",
        "an unknown value falls back to si": r["bogus"] == "si",
        "unreadable storage falls back to si": r["throwing"] == "si",
        "isSkin takes si and kagent only": r["is"] == [True, True, False, False, False],
        "storeSkin writes kagent.skin": r["stored"] == "kagent",
        "requestSkin dispatches kagent-skin": r["event"] == "kagent-skin" and r["detail"] == "si",
        "readAppliedSkin reads data-skin": r["appliedKagent"] == "kagent",
        "readAppliedSkin defaults to si": r["appliedEmpty"] == "si" and r["appliedBogus"] == "si",
    }
    for name, good in checks.items():
        print(f"{'PASS' if good else 'FAIL'} {name}")
    good = all(checks.values()) and contrast(css)
    print(f"SKIN {'OK' if good else 'FAILED'}")
    return 0 if good else 1


if __name__ == "__main__":
    sys.exit(main())
