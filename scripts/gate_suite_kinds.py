#!/usr/bin/env python3
"""Which suites of the gate start the real daemon (docs/specs/factory.md section 11.2.1). A report: the suites step does not use it.

Usage: gate_suite_kinds.py [--root DIR]   one line per suite, then the count of each kind
A suite is read with the libraries it imports (one level). `real`: it or a library starts target/debug/kagentd. `none`: no file of it names the
daemon, and it starts no program that could. `unknown`: neither can be shown; it counts as real."""
import argparse, collections, os, re, sys

sys.dont_write_bytecode = True
import gate_suites

REAL = re.compile(r"target/debug/kagentd\b|\bstart_daemon\(|\bEnv\(")
# What could start it unseen: the daemon's name in another form, a program, another script, a module that is not a plain import.
UNSEEN = re.compile(r"kagentd|subprocess|os\.(system|exec|spawn|popen)|importlib|__import__|runpy|exec\(")


def kind(root, name):
    if not name.endswith(".py"):
        return "unknown"  # a shell suite: what it sources and starts is not followed
    files = [f"scripts/{name}", *sorted(gate_suites.imports_of(root, name))]
    texts = [open(os.path.join(root, f), errors="replace").read() for f in files]
    if any(REAL.search(t) for t in texts):
        return "real"
    return "unknown" if any(UNSEEN.search(t) for t in texts) else "none"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
    root = ap.parse_args().root
    kinds = {n: kind(root, n) for n in gate_suites.suites(root)}
    for n, k in kinds.items():
        print(f"{k:8}{n}")
    count = collections.Counter(kinds.values())
    print(f"KINDS {count['real']} real, {count['none']} none, {count['unknown']} unknown")


if __name__ == "__main__":
    main()
