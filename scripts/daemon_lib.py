"""How a suite starts a test daemon (docs/specs/shell.md section 3, docs/IMPLEMENTATION.md the test seams): on a temporary KAGENT_HOME,
with the services of the machine switched off or pointed at nothing, so a result never depends on what runs on the machine and a test
never touches a service of its owner.

- KAGENT_NO_TRAY, KAGENT_NO_NOTIFY: no tray icon, no desktop notification.
- KAGENT_FAKE_OLLAMA (debug builds only, crates/kagentd/src/seams.rs): the address of Ollama. By default a loopback port that is closed
  now, never 127.0.0.1:11434; a suite with an Ollama stand-in passes its address in `ollama=`."""
import os, socket


def closed_base():
    """A loopback address with nothing listening (a port that was free a moment ago)."""
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return f"http://127.0.0.1:{s.getsockname()[1]}"


def test_env(home, port=None, ollama=None, **extra):
    """The environment of a test daemon: the process's own, with KAGENT_HOME and the switches above."""
    env = dict(os.environ, KAGENT_HOME=home, KAGENT_NO_TRAY="1", KAGENT_NO_NOTIFY="1", KAGENT_FAKE_OLLAMA=ollama or closed_base(), **extra)
    if port:
        env["KAGENT_PORT"] = str(port)
    return env
