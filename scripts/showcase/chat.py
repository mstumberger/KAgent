"""Showcase scenes of the area Chat and conversations: a picture and a PDF in a message, a fork, projects, the memory tree, the context
view and the import of other agents' sessions."""
import base64, io, json
from showcase import borrow, scene

fork, _ = borrow("test-fork-web.py")
memory, _ = borrow("test-memory-web.py")
context, CONTEXT_ROUTES = borrow("test-context-web.py")
import context_leave_web_lib as leaving
imports, _ = borrow("test-mcp-import-web.py")
projects, _ = borrow("test-projects-settings-web.py")
AT = "2026-12-22T{:02d}:00:00Z"
WEB, API = "/home/alex/projects/website", "/home/alex/projects/api-server"
PROJECTS = [{"path": WEB, "name": "website", "agentsMd": True}, {"path": API, "name": "api-server", "agentsMd": False}]


def error_picture():
    """An invented error dialog, drawn here (no file of anyone's)."""
    from PIL import Image, ImageDraw, ImageFont
    img = Image.new("RGB", (640, 360), (236, 238, 241))
    d = ImageDraw.Draw(img)
    d.rectangle((0, 0, 640, 44), fill=(52, 58, 70))
    d.text((18, 12), "Backup", fill=(255, 255, 255), font=ImageFont.load_default(size=20))
    d.ellipse((40, 90, 100, 150), fill=(214, 64, 64))
    d.text((62, 100), "!", fill=(255, 255, 255), font=ImageFont.load_default(size=36))
    big, small = ImageFont.load_default(size=24), ImageFont.load_default(size=18)
    d.text((130, 92), "The backup could not finish", fill=(30, 30, 30), font=big)
    d.text((130, 134), "Not enough space on the target disk:", fill=(60, 60, 60), font=small)
    d.text((130, 160), "2.1 GB free, 14.8 GB needed.", fill=(60, 60, 60), font=small)
    d.rounded_rectangle((470, 290, 610, 334), radius=6, fill=(52, 110, 200))
    d.text((515, 301), "Close", fill=(255, 255, 255), font=small)
    out = io.BytesIO()
    img.save(out, format="PNG")
    return base64.b64encode(out.getvalue()).decode()


PDF = ("[document 1 \"invoice-december.pdf\", artifact a1b2c3, 2 pages]\nInvoice 2026-118, Cloud Storage Plus, 2 TB plan, 9.99 per month.\n"
       "[end of document 1]")
PICTURE_CHAT = [
    {"role": "user", "content": "My backup stopped with this. And is the storage plan in this invoice big enough?\n" + PDF,
     "images": [{"id": "im1", "mime": "image/png", "width": 640, "height": 360, "bytes": 21000}]},
    {"role": "assistant", "content": "The backup needs 14.8 GB on the target disk and only 2.1 GB are free.\n\n"
     "The invoice is for the 2 TB plan, which is plenty: the backup of this machine is about 15 GB. Free space on the target disk "
     "or point the backup at the cloud storage instead."},
]
FORK_MSGS = [{"role": "user", "content": "The Wi-Fi drops every night around two."},
             {"role": "assistant", "content": "The router log shows a channel change at 02:00. Try a fixed channel, or turn off the nightly scan."},
             {"role": "user", "content": "Let us try the fixed channel first."},
             {"role": "assistant", "content": "Channel 36 is the quietest here. Set it in the router, then we watch tonight."}]
FORKS = {
    "s1": {"title": "Wi-Fi drops at night", "updatedAt": AT.format(9)},
    "s2": {"title": "Wi-Fi: turn off the scan", "updatedAt": AT.format(10), "renamed": True, "forkedFrom": {"session": "s1", "title": "Wi-Fi drops at night", "messageIndex": 1}},
    "s3": {"title": "Slow boot", "updatedAt": AT.format(8)},
}


async def fork_dialog(page):
    await page.until("document.querySelectorAll('.sb-item').length >= 3", "the list")
    await page.js(f"{fork.row('Wi-Fi drops at night')}.querySelector('.sb-row-main').click()")
    await page.until(f"!!({fork.bubble('Let us try the fixed channel first.')})", "the transcript")
    await page.js(f"{fork.bubble(FORK_MSGS[1]['content'])}.querySelector('[data-testid=fork-here]').click()")
    await page.until(f"!!{fork.FIELD}", "the name dialog")
    await page.js(f"(() => {{ const i = {fork.FIELD}; const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'Wi-Fi: a new router'); i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")


def project_list():
    e = projects.ENTRY
    projects.STATE["added"] = [e(WEB, "website"), e(API, "api-server")]
    projects.STATE["available"] = [{"path": "/home/alex/projects/blog", "name": "blog", "agentsMd": False}]
    projects.MEMS[:] = [dict(m, path=f"/m/{m['name']}.md") for m in (
        mem("website-deploy", "project", project=WEB, content="Deploy only after the form tests pass.", description="how the website is deployed"),
        mem("website-tests", "project", source="agent", reviewed=False, project=WEB, content="The form tests run with the unit tests.", description="where the form tests are"))]


async def open_project(page):
    await page.until(f"{projects.ROWS}.length === 2 && !!document.querySelector('.pj-detail')", "the projects page")


SIDEBAR = {
    "s1": {"title": "Fix the contact form", "updatedAt": AT.format(11), "project": WEB},
    "s2": {"title": "Run the unit tests", "updatedAt": AT.format(9), "project": WEB},
    "s3": {"title": "Add the health route", "updatedAt": AT.format(10), "project": API, "pinned": True},
    "s4": {"title": "Rate limit the login", "updatedAt": AT.format(6), "project": API},
    "s5": {"title": "Why is the fan loud", "updatedAt": AT.format(7)},
}
PROJECT_CHAT = [{"role": "user", "content": "The contact form sends an empty message without an error."},
                {"role": "assistant", "content": "This conversation belongs to the website project, so I read its rules first. The form has no check for an empty message: "
                 "I add one and a test for it. Shall I go on?"}]


def mem(name, type_, **kw):
    out = memory.mem(name, type_, **kw)
    out["path"] = f"/home/alex/.config/kagent/memory/{name}.md"
    return out


def memories():
    m = mem
    memory.STATE["core"] = [m("user", "user", content="Alex, prefers short answers"), m("machine", "machine", content="A workstation with one 12 GB graphics card")]
    memory.STATE["memories"] = [
        m("answer-style", "feedback", content="Short answers, commands in a code block.", description="how Alex likes answers"),
        m("backup-target", "machine", content="Backups go to the second disk every night.", description="where the backups go"),
        m("website-deploy", "project", project=WEB, content="Deploy only after the form tests pass. See [[website-tests]].", description="how the website is deployed"),
        m("website-tests", "project", source="agent", reviewed=False, project=WEB, content="The form tests run with the unit tests.", description="where the form tests are"),
        m("api-ports", "project", project=API, content="The api server listens on 8080 in development.", description="ports of the api server"),
        m("router-channel", "reference", source="agent", reviewed=False, content="The Wi-Fi works best on channel 36.", description="the quiet Wi-Fi channel"),
    ]


async def open_memory(page):
    await page.until("!!document.querySelector('.mem-folder')", "the tree")
    await page.js("document.querySelector('.mem-leaf[data-memory=website-deploy]')?.click() || [...document.querySelectorAll('.mem-folder')].find(f => f.dataset.folder.includes('website'))?.click()")
    await page.until("document.body.innerText.includes('Deploy only after the form tests pass')", "the memory", seconds=5)
    await page.js("document.querySelector('.mem-folder').closest('.ui-card, section, .mem-tree')?.scrollIntoView({block: 'start'})")


def context_view():
    p = context.part
    context.STATE["view"] = context.view(used=61_200, model="anthropic::claude-sonnet-4-6", parts=[p("system", "System prompt", 9_800), p("tools", "Tools", 21_400), p("messages", "Messages", 30_000)],
                                         total={"requests": 9, "input": 241_000, "cached": 198_000, "output": 6_400, "reasoning": 1_200, "costUsd": 0.31})


async def open_context(page):
    await page.until("!!document.querySelector('.cx-ring')", "the ring")
    await page.click(".cx-ring")
    await page.until("!!document.querySelector('.cx-card')", "the context card")


def context_detail():
    """The same conversation with its detail: invented items that add up to their parts."""
    context_view()
    i = context.context_item
    memory = [i("user.md", "user.md", 1_300), i("machine.md", "machine.md", 900), i("map", "Memory map", 400)]
    system = [i("rules", "Rules of KAgent", 4_600), i("memory", "Memory files", 2_600, children=memory), i("skills", "Skills index", 1_400), i("agents", "AGENTS.md", 1_200)]
    tools = [i("files", "files", 8_200, count=6), i("shell", "shell", 6_100, count=3), i("web", "web", 4_300, count=2), i("mcp", "mcp__browser", 2_800, count=9)]
    owner = i("owner", "Owner", 4_000, count=1, children=[i("m0", CONTEXT_CHAT[0]["content"], 4_000, index=0)])
    messages = [owner, i("assistant", "Assistant", 26_000, count=1)]
    context.DETAIL_STATE["data"] = {"groups": [{"part": "system", "items": system}, {"part": "tools", "items": tools}, {"part": "messages", "items": messages}],
                                    "notSent": {"tools": [{"group": "network", "count": 9, "chars": 12_300}, {"group": "calendar", "count": 3, "chars": 4_100}],
                                                "skillsByName": ["pdf", "spreadsheets", "release-notes"], "shortened": {"count": 3, "chars": 41_000}}}


async def open_parts(page):
    await open_context(page)
    await page.until("!!document.querySelector('.cx-legend button.cx-line')", "the parts with a chevron")
    await page.click(".cx-legend li[data-part=system] button.cx-line")
    await page.click('.cx-card [data-item="system/memory"]')


async def open_unsent(page):
    await open_context(page)
    await page.until("!!document.querySelector('.cx-card [data-not-sent] button')", "what was not sent")
    await page.click(".cx-card [data-not-sent] button")
    await page.js("document.querySelector('.cx-card [data-not-sent]').scrollIntoView({block: 'end'})")


def context_leave():
    """The same conversation with one server left out already."""
    context_view()
    leaving.LEAVE["off"] = {"mcpServers": ["docs"]}
    context.DETAIL_STATE["data"] = leaving.leave_detail()


async def open_leave(page):
    await open_context(page)
    await page.until("!!document.querySelector('.cx-legend button.cx-line')", "the parts with a chevron")
    await page.click(".cx-legend li[data-part=tools] button.cx-line")
    await page.click('.cx-card [data-item="tools/web"]')
    await page.until(f"!!document.querySelector(\"{leaving.row('tool:web_fetch')}\")", "the tool")
    # As on a screen with a mouse, where the button shows on the row in focus.
    await page.js(leaving.NO_TOUCH_RULE)
    await page.js(f"document.querySelector(\"{leaving.button('tool:web_fetch')}\").focus()")


CONTEXT_CHAT = [{"role": "user", "content": "Summarise the last week of the server log."},
                {"role": "assistant", "content": "Three restarts of the web service, all after the nightly update, and one full disk warning on Tuesday."}]


def scan():
    imports.SCAN.update(imports.scan_of(True))
    for src in imports.SCAN["sources"]:
        for p in src["projects"]:
            p["folder"] = p["folder"].replace("/home/me/code", "/home/alex/projects")
            p["key"] = p["key"].replace("home-me-code", "home-alex-projects").replace("/home/me/code", "/home/alex/projects")


SCENES = [
    scene("chat-pictures-pdf-1", "plenty", ready=".bubble", sessions={"s1": {"title": "The backup stopped", "updatedAt": AT.format(9)}},
          messages={"s1": PICTURE_CHAT}, images={"s1": {"im1": error_picture()}}),
    scene("fork-edit-1", "Wi-Fi: turn off the scan", ready=".sb-list", after=fork_dialog, handlers=[fork.fork_route], sessions=FORKS,
          messages={"s1": FORK_MSGS, "s2": FORK_MSGS[:2]}),
    scene("projects-1", "website-deploy", hash="&view=settings&section=projects", ready=".ui-section-scroll", before=project_list, after=open_project,
          handlers=[projects.projects_route], sessions=SIDEBAR, messages={"s1": PROJECT_CHAT}, dirs=[WEB, API], projects=[],
          rule_views={WEB: dict(projects.RULE_VIEW, folder=WEB)}, ticket_projects=[{"id": "p1", "path": WEB, "name": "website", "prefix": "WE", "count": 3}], tickets=[]),
    scene("memory-tree-1", "Deploy only after the form tests pass", hash="&view=settings&section=memory", ready=".ui-row", before=memories, after=open_memory,
          handlers=[memory.memory_route]),
    scene("context-view-1", "Compact", ready=".cx-ring", before=context_view, after=open_context, handlers=CONTEXT_ROUTES,
          sessions={"s1": {"title": "The server log", "updatedAt": AT.format(9)}}, messages={"s1": CONTEXT_CHAT}),
    scene("context-detail-1", "Memory files", ready=".cx-ring", before=context_detail, after=open_parts, handlers=CONTEXT_ROUTES,
          sessions={"s1": {"title": "The server log", "updatedAt": AT.format(9)}}, messages={"s1": CONTEXT_CHAT}),
    scene("context-detail-2", "Not sent now", ready=".cx-ring", before=context_detail, after=open_unsent, handlers=CONTEXT_ROUTES,
          sessions={"s1": {"title": "The server log", "updatedAt": AT.format(9)}}, messages={"s1": CONTEXT_CHAT}),
    scene("context-leave-out-1", "left out of this conversation", ready=".cx-ring", before=context_leave, after=open_leave, handlers=CONTEXT_ROUTES,
          sessions={"s1": {"title": "The server log", "updatedAt": AT.format(9)}}, messages={"s1": CONTEXT_CHAT}),
    scene("import-sessions-1", "Claude Code", hash="&view=settings&section=import", ready=".ui-section-scroll", before=scan, handlers=[imports.import_route]),
]
