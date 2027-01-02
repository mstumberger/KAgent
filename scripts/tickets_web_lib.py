"""The data the tickets suite and its modules share (moved from test-tickets-web.py): the projects, the tickets and the CFG the mock is opened with."""
from picker_web_lib import ticket

P1, P2 = "/home/me/code/kagent", "/home/me/code/web-ui"
PROJECTS = [{"id": "inbox", "path": None, "name": "Inbox", "prefix": "IN", "count": 1}, {"id": "kagent-1", "path": P1, "name": "kagent", "prefix": "KA", "count": 6}, {"id": "web-ui-1", "path": P2, "name": "web-ui", "prefix": "WU", "count": 1}]
TICKETS = [
    ticket("KA-1", "Fix the overlay focus", "in_progress", priority="high", labels=["ui"], assignee="owner", description="The **overlay** loses focus.", doneWhen=["focus stays after a click"]),
    ticket("KA-2", "Review the usage card", "in_review", priority="medium", labels=["ui", "usage"], description="See [the page](https://evil.example/x).", outsideText=True),
    ticket("KA-3", "Write the release notes", "todo", labels=["docs"], outOfLine=[
        {"id": "KA-1:state", "source": "KA-1", "kind": "state", "what": "state: todo -> dropped", "at": "2026-11-28T09:30:00Z"},
        {"id": "KA-1:scope", "source": "KA-1", "kind": "scope", "what": "title, description changed", "at": "2026-11-28T09:40:00Z"}]),
    ticket("KA-4", "Think about the plasmoid", "backlog", priority="low"),
    ticket("KA-5", "Ship v0.0.2", "done"),
    ticket("KA-6", "Old idea", "dropped"),
    ticket("WU-1", "Dark theme for the web UI", "todo", project=P2, labels=["ui"]),
    ticket("IN-1", "Renew the certificate", "todo", project=None, priority="urgent"),
]
CFG = dict(tickets=TICKETS, ticket_projects=PROJECTS, projects=[{"path": P1, "name": "kagent", "agentsMd": True}, {"path": P2, "name": "web-ui", "agentsMd": False}], dirs={P1, P2},
           sessions={"s1": {"title": "Chat", "updatedAt": "2026-11-28T09:00:00Z"}})
RELATED = {"KA-1": {"key": "KA-1", "truncated": True, "related": [
    {"kind": "ticket", "id": "KA-2", "title": "Review the usage card", "state": "in_review", "why": ["its child", "shares words: overlay, focus, click"], "score": 8},
    {"kind": "run", "id": "run_1", "title": "Fix the loop", "state": "working", "why": ["this is the run's ticket"], "score": 5},
    {"kind": "conversation", "id": "s1", "title": "Chat about focus", "why": ["linked on this ticket"], "score": 5},
    {"kind": "change", "id": "c1", "title": "edit_file src/focus.rs", "why": ["made in a linked conversation"], "score": 4}]}}
CFG["ticket_related"] = RELATED
HASH = "&view=tickets"
ROWS = "[...document.querySelectorAll('.tk-item')].map(r => r.dataset.key)"
SHOW = {"in_progress": "KA-1", "in_review": "KA-2"}
