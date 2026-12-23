"""Showcase scenes of the areas Time, calendar and markets and Other programs: the day in the Time view, and a program's tools on
Settings -> MCP servers."""
from showcase import borrow, scene

times, TIME_ROUTES = borrow("test-time-web.py")
mcp, _ = borrow("test-mcp-import-web.py")


def day():
    times.reset_state()
    times.STATE["rows"] = [
        {"start": "09:00", "end": "10:30", "issue": "WE-7", "comment": "the contact form shows an error for an empty message", "estimated": False, "evidence": "git", "color": "blue"},
        {"start": "10:45", "end": "11:30", "issue": "WE-8", "comment": "review of the login rate limit", "estimated": True, "evidence": ""},
    ]


def jira_day(method, path, body):
    """What Jira already has for the day: nothing yet (the stand-in of a connected Jira; the Time view never writes to it)."""
    if path == "/api/time/jira/worklogs" and method == "GET":
        return 200, {"backend": "rest", "date": times.DAY, "worklogs": []}
    return None


def code_graph(method, path, body):
    """The page's other card, the code graph: off."""
    if path == "/api/code-graph" and method == "GET":
        return 200, {"enabled": False, "checkout": "", "allowLinks": [], "uv": None, "checkoutError": None, "projects": []}
    return None


async def to_day(page):
    await page.until("!!document.querySelector('[data-testid=time-day]')", "the day")


def tool(name, description, enabled, read_only):
    return dict(mcp.tool(name, description, enabled=enabled, read_only=read_only), fullName=f"mcp__notes__{name}")


def servers():
    s = mcp.server("notes", tools=[tool("search_notes", "Search the notes by words.", True, True), tool("read_note", "Read one note.", True, True),
                                   tool("add_note", "Add a note to a folder.", False, False)])
    s.update(command="notes-mcp", args=["--folder", "/home/alex/Notes"], env=[])
    mcp.MCP.update(enabled=True, error=None, servers=[s])


async def to_servers(page):
    await page.until("document.body.innerText.includes('search_notes')", "the server's tools")


SCENES = [
    scene("time-calendar-markets-1", "Planned worklog", hash="&view=time", before=day, after=to_day, handlers=[jira_day] + TIME_ROUTES,
          settings={"tracker": {"enabled": True}}, sidebar=False),
    scene("telegram-mcp-extension-1", "search_notes", hash="&view=settings&section=mcp", ready=".ui-section-scroll", before=servers, after=to_servers,
          handlers=[mcp.route, code_graph]),
]
