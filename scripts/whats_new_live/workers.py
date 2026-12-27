"""Workers of a run, scripted: the planner, the implementer and the reviewer answer as their jobs ask (the shapes of workflows.md)."""
import json

AXES = {k: {"level": "low", "why": "only the task's own file changes"} for k in ("risk", "impact", "attention")}
REPORT = "Result: {}\nVerified: read the file back\nNot verified: nothing else\nOpen questions: none"


def fence(value):
    return "```json\n" + json.dumps(value) + "\n```"


def workers(path, content="walk notes\n", hold=None):
    """A hook of the fake model: the implementer writes `path`, the reviewer finds nothing, a planner plans one task. `hold` (a
    threading.Event): the implementer's last answer waits for it, so a run can be watched while it works."""
    def hook(body):
        messages = body.get("messages") or []
        everything = json.dumps(messages, ensure_ascii=False)
        if "You are a subagent" not in everything:
            return None
        job = next((str(m.get("content")) for m in messages if m.get("role") == "user" and "Your job:" in str(m.get("content"))), "")
        done = any(m.get("role") == "tool" for m in messages)
        if "axes" in job:
            return ("text", "Looks right.\n" + fence({"axes": AXES, "findings": []}))
        if "plan as ONE fenced json block" in job or "plan holds the plan" in job:
            task = {"id": "T1", "title": "Add the notes file", "description": "Add NOTES.md", "done_when": ["NOTES.md exists"], "depends_on": [], "files": ["NOTES.md"], "may_change": ["NOTES.md"]}
            return ("text", "The plan.\n" + fence({"summary": "one file", "tasks": [task]}))
        if done:
            if hold:
                hold.wait(60)
            return ("text", REPORT.format("NOTES.md is written"))
        return ("tool", "write_file", {"path": path, "content": content})
    return hook


def run_id(made):
    run = made.get("run") or made.get("data") or made
    return run["id"]


def _step(sid, role, **extra):
    return {"id": sid, "role": role, **extra}


PUSH_WORKFLOW = {"name": "walk-push", "description": "The walk's own workflow with a push step.", "steps": [
    _step("build", "implementer", for_each="task", isolation="worktree", worker={"kind": "subagent", "profile": "implementer"}),
    _step("review", "reviewer", for_each="task", worker={"kind": "subagent", "profile": "reviewer"}, on_changes={"back_to": "build", "max_rounds": 2, "then": "owner"}),
    _step("push", "orchestrator", do="push", remote="origin"),
    _step("wrap", "orchestrator", do="summary")]}
