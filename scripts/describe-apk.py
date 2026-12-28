#!/usr/bin/env python3
"""Describe the owner's signed app for the Gateway (docs/specs/remote.md sections 8.5 and 14.1).

    scripts/describe-apk.py FILE.apk [--build-tools DIR]

Writes FILE.json: the version, the commit of this checkout, the size, the SHA-256 and the certificate the APK is signed with. It signs
nothing and asks for no key. It needs aapt2 and apksigner of the Android build tools (the newest under $ANDROID_HOME, or DIR).
"""
import argparse
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys

APP = "org.kagent.app"
MOST = 200 * 1024 * 1024
REPO = pathlib.Path(__file__).resolve().parent.parent


def die(why):
    sys.exit("refused: " + why)


def run(*command):
    done = subprocess.run([str(c) for c in command], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if done.returncode != 0:
        die("%s failed: %s" % (pathlib.Path(str(command[0])).name, (done.stderr or done.stdout).strip()))
    return done.stdout


def git(*args):
    return run("git", "-C", REPO, *args).strip()


def newest_tools():
    home = os.environ.get("ANDROID_HOME")
    if not home:
        die("ANDROID_HOME is not set (or name the folder with --build-tools)")
    found = [d for d in (pathlib.Path(home) / "build-tools").glob("*") if re.fullmatch(r"\d+(\.\d+)*", d.name)]
    if not found:
        die("no build tools in %s/build-tools" % home)
    return max(found, key=lambda d: [int(n) for n in d.name.split(".")])


def describe(apk, tools):
    if not apk.is_file() or apk.is_symlink() or apk.suffix != ".apk":
        die("%s is not an .apk file" % apk)
    size = apk.stat().st_size
    if not 0 < size <= MOST:
        die("%s has %d bytes: at most %d are offered" % (apk, size, MOST))
    if git("status", "--porcelain"):
        die("uncommitted changes in %s: the app is published from a commit" % REPO)
    if not git("branch", "-r", "--contains", "HEAD"):
        die("HEAD is on no remote branch: push it first")
    package = re.match(r"package: name='([^']*)' versionCode='(\d+)' versionName='([^']*)'", run(tools / "aapt2", "dump", "badging", apk))
    if not package:
        die("aapt2 names no package and version")
    if package[1] != APP:
        die("this is %s, not %s: a debug build is never offered" % (package[1], APP))
    signed = run(tools / "apksigner", "verify", "--print-certs", apk)
    signers = re.findall(r"^Signer .*certificate SHA-256 digest: ([0-9a-f]{64})$", signed, re.M)
    if len(signers) != 1:
        die("the APK has %d signers, not one" % len(signers))
    if "CN=Android Debug" in signed:
        die("the APK is signed with Android's debug key")
    with apk.open("rb") as f:
        digest = hashlib.sha256(f.read()).hexdigest()
    return {"versionCode": int(package[2]), "versionName": package[3], "commit": git("rev-parse", "HEAD"), "bytes": size, "sha256": digest, "signerSha256": signers[0]}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("apk", type=pathlib.Path)
    ap.add_argument("--build-tools", type=pathlib.Path)
    a = ap.parse_args()
    said = describe(a.apk, a.build_tools or newest_tools())
    out = a.apk.with_suffix(".json")
    out.write_text(json.dumps(said, indent=2) + "\n")
    print("%s: %s (%d), commit %s" % (out, said["versionName"], said["versionCode"], said["commit"][:12]))


if __name__ == "__main__":
    main()
