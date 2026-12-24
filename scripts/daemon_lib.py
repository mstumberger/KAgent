"""How a suite starts a test daemon (docs/specs/shell.md section 3, docs/IMPLEMENTATION.md the test seams): on a temporary KAGENT_HOME,
on a port of its own, with the services of the machine switched off or pointed at nothing, so a result never depends on what runs on
the machine and a test never touches a service of its owner.

- Port 7878 is the owner's daemon's: a test daemon never binds it and a suite never talks to it, whether the owner's daemon runs or not
  (a test daemon on it would answer his windows, widget, Plasma widget and launchers, and his service could not start). `free_port()`
  gives a spare loopback port; `test_env()` refuses 7878 and a KAGENT_HOME outside a temporary folder (`guard()`), loudly.
- KAGENT_NO_TRAY, KAGENT_NO_NOTIFY: no tray icon, no desktop notification (a daemon under KAGENT_HOME shows no tray and claims no
  session bus name anyway: crates/kagentd/src/instance.rs).
- KAGENT_FAKE_CODER_BIN (debug builds only, crates/kagentd/src/coders/mod.rs): the binary of every coding agent that has none set, by
  default a path that does not exist, so a test daemon never starts the owner's real `claude` (the desk plans a ready ticket at once).
- KAGENT_FAKE_OLLAMA (debug builds only, crates/kagentd/src/seams.rs): the address of Ollama. By default a loopback port that is closed
  now, never 127.0.0.1:11434; a suite with an Ollama stand-in passes its address in `ollama=`.
- HOME is `<KAGENT_HOME>/home` (made here), never the owner's home: the daemon's default models folder (`~/models`) and everything else
  it finds through HOME are then inside the temporary folder, so a suite can never see, pin, move or delete the owner's `~/models`
  (models-folder.md section 10, the fix round's M5). KAGENT_TEST_TEMP_MODELS=1 (debug builds only, and only when KAGENT_HOME is inside a
  temporary folder: crates/kagentd/src/local_models/settings.rs `temp_models_ok`) lets a models folder inside the temporary folder pass,
  so a suite keeps its models folder at `<KAGENT_HOME>/models-folder` (`models_folder(home)`). A suite that needs the real HOME for the
  daemon passes `HOME=` in `extra` and says why.
- A test stops only the process it started (its `Popen`), never one found by name (`pkill`, `killall`, `pgrep` and a kill)."""
import os, socket, tempfile

OWNER_PORT = 7878


class Refused(RuntimeError):
    """A test daemon would reach the owner's daemon or his folders."""


def closed_base():
    """A loopback address with nothing listening (a port that was free a moment ago)."""
    return f"http://127.0.0.1:{free_port()}"


def free_port():
    """A loopback port that is free now and is not the owner's."""
    while True:
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        if port != OWNER_PORT:
            return port


def temp_roots():
    """The temporary folders a test home may live in."""
    return {os.path.realpath(r) for r in (tempfile.gettempdir(), "/tmp")}


def guard(home, port):
    """Refuse a test daemon on the owner's port or with a home that is not a folder inside a temporary folder."""
    try:
        port = int(port)
    except (TypeError, ValueError):
        raise Refused(f"a test daemon needs a port of its own (got {port!r}); daemon_lib.free_port() gives one")
    if port == OWNER_PORT:
        raise Refused(f"a test daemon never binds port {OWNER_PORT}: it is the owner's daemon's (use daemon_lib.free_port())")
    if not home:
        raise Refused("a test daemon needs a KAGENT_HOME (tempfile.mkdtemp())")
    real = os.path.realpath(home)
    inside = any(os.path.commonpath([real, root]) == root and real != root for root in temp_roots())
    if not inside:
        raise Refused(f"KAGENT_HOME {home!r} is not inside a temporary folder ({', '.join(sorted(temp_roots()))}): a test never uses the owner's folders")
    return port


def test_env(home, port, ollama=None, **extra):
    """The environment of a test daemon: the process's own, with KAGENT_HOME, KAGENT_PORT and the switches above."""
    port = guard(home, port)
    # KAGENT_PRIV: a test daemon never reaches the real root helper (sudo), not even for its `info` (priv-ops.md section 6.7).
    extra.setdefault("KAGENT_PRIV", "/nonexistent/kagent-priv")
    # KAGENT_FAKE_CODER_BIN: a test daemon never starts the owner's real Claude Code, Codex, OpenCode or Antigravity (a ready ticket is
    # planned by Claude Code at once, factory.md section 5): every tool without a binary of its own is this missing program.
    extra.setdefault("KAGENT_FAKE_CODER_BIN", "/nonexistent/kagent-coder")
    if "HOME" not in extra:
        os.makedirs(os.path.join(home, "home"), mode=0o700, exist_ok=True)
        extra["HOME"] = os.path.join(home, "home")
    extra.setdefault("KAGENT_TEST_TEMP_MODELS", "1")
    return dict(os.environ, KAGENT_HOME=home, KAGENT_PORT=str(port), KAGENT_NO_TRAY="1", KAGENT_NO_NOTIFY="1", KAGENT_FAKE_OLLAMA=ollama or closed_base(), **extra)


def models_folder(home):
    """A models folder for a test daemon, inside its temporary KAGENT_HOME (made 0700 here): never in the owner's home."""
    path = os.path.join(os.path.realpath(home), "models-folder")
    os.makedirs(path, mode=0o700, exist_ok=True)
    return path

