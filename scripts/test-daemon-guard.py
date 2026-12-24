#!/usr/bin/env python3
"""The suite library refuses what would reach the owner's daemon (daemon_lib.py): a test daemon on port 7878 and a KAGENT_HOME that is
not a folder inside a temporary folder are refused loudly, before any process starts; the ports it gives out are never 7878; the web
suites' daemon address is not 7878 either. No daemon is started, nothing listens, no network. Run from the repo root or scripts/."""
import os, shutil, sys, tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import daemon_lib  # noqa: E402


def refused(home, port):
    try:
        daemon_lib.test_env(home, port)
    except daemon_lib.Refused as e:
        return str(e)
    return ""


def main():
    results = {}
    home = tempfile.mkdtemp(prefix="kagent-guard-")
    try:
        results["port 7878 is refused, with the reason"] = "7878" in refused(home, 7878)
        results["port 7878 as text is refused too"] = "7878" in refused(home, "7878")
        results["no port is refused (there is no default)"] = refused(home, None) != ""
        results["the owner's config folder as KAGENT_HOME is refused"] = "temporary" in refused(os.path.expanduser("~/.config/kagent"), daemon_lib.free_port())
        results["the owner's data folder as KAGENT_HOME is refused"] = "temporary" in refused(os.path.expanduser("~/.local/share/kagent"), daemon_lib.free_port())
        results["the home folder as KAGENT_HOME is refused"] = refused(os.path.expanduser("~"), daemon_lib.free_port()) != ""
        results["the temporary folder itself is refused (a folder inside it is needed)"] = refused(tempfile.gettempdir(), daemon_lib.free_port()) != ""
        results["a way out of the temporary folder with .. is refused"] = refused(os.path.join(home, "..", "..", "home"), daemon_lib.free_port()) != ""
        link = os.path.join(home, "link")
        os.symlink(os.path.expanduser("~"), link)
        results["a link inside the temporary folder to the home folder is refused"] = refused(link, daemon_lib.free_port()) != ""
        port = daemon_lib.free_port()
        env = daemon_lib.test_env(home, port)
        results["a temporary home and a free port are accepted"] = env["KAGENT_HOME"] == home and env["KAGENT_PORT"] == str(port) and env["KAGENT_NO_TRAY"] == "1"
        results["free ports are never 7878 (200 tries)"] = all(daemon_lib.free_port() != 7878 for _ in range(200))
        results["the default Ollama stand-in is never the real one"] = ":11434" not in env["KAGENT_FAKE_OLLAMA"]
        # The daemon's HOME is inside its temporary folder: its default models folder is never the owner's ~/models (fix round M5).
        results["the test daemon's HOME is <KAGENT_HOME>/home, never the owner's home"] = env["HOME"] == os.path.join(home, "home") and os.path.isdir(env["HOME"]) and os.path.realpath(env["HOME"]) != os.path.realpath(os.path.expanduser("~"))
        results["the temporary models folder seam is set and its folder is inside the temporary home"] = env["KAGENT_TEST_TEMP_MODELS"] == "1" and daemon_lib.models_folder(home).startswith(os.path.realpath(home) + "/")
        try:
            import picker_web_lib
            results["the web suites' daemon address is not the owner's port"] = picker_web_lib.DAEMON_PORT != 7878 and ":7878" not in picker_web_lib.DAEMON
        except ImportError as e:  # websockets missing: the library cannot load at all
            results[f"the web suites' library loads ({e})"] = False
    finally:
        shutil.rmtree(home, ignore_errors=True)
    bad = [k for k, v in results.items() if not v]
    for k, v in results.items():
        print("PASS" if v else "FAIL", k)
    print(f"GUARD {'OK' if not bad else 'FAILED'}: {len(results) - len(bad)}/{len(results)} checks")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
