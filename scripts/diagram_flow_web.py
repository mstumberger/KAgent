"""The layout of a flow (docs/specs/diagrams.md section 9.2) without a browser: scripts/diagram-flow/main.ts, built by vite and run by node, checks the
eight graphs of the trial, hand-made graphs at the limits and 1000 random ones against the rules of the spec. scripts/test-diagram-web.py imports
this; alone: python3 scripts/diagram_flow_web.py. FLOW_COUNT and FLOW_SEED try more or other random graphs."""
import os, shutil, subprocess, sys, tempfile


def run(results, root):
    """The checks of main.ts as entries of `results`."""
    out = tempfile.mkdtemp(prefix=".dg-flow.", dir=f"{root}/web")
    try:
        subprocess.run([f"{root}/web/node_modules/.bin/vite", "build", "--ssr", f"{root}/scripts/diagram-flow/main.ts", "--outDir", out, "--emptyOutDir", "--logLevel", "error"],
                       cwd=f"{root}/web", check=True, timeout=120)
        entry = next(f for f in os.listdir(out) if f.startswith("main."))
        said = subprocess.run(["node", f"{out}/{entry}"], capture_output=True, text=True, timeout=600)
        checks = 0
        for line in said.stdout.splitlines():
            if line.startswith(("PASS ", "FAIL ")):
                checks += 1
                results[line[5:]] = line.startswith("PASS ")
            elif line.startswith("INFO "):
                print("  " + line[5:])
        results["flow: the checks ran to the end"] = said.returncode == 0 and checks > 50
        if said.returncode:
            print(said.stderr[-3000:])
    finally:
        shutil.rmtree(out, ignore_errors=True)


if __name__ == "__main__":
    found = {}
    run(found, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    bad = [name for name, ok in found.items() if not ok]
    print("\n".join(f"FAIL {name}" for name in bad) or f"all {len(found)} checks passed")
    sys.exit(1 if bad else 0)
