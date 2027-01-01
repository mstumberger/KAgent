"""Chat and conversations: pictures and PDFs, the context view, fork and edit, imported sessions, the memory tree, projects,
spreadsheets and presentations."""
import asyncio, json, os, uuid, zipfile, zlib

import live_lib
from whats_new_live.harness import Failed, check


def make_pdf(path, text):
    """A one-page PDF with a text layer."""
    stream = f"BT /F1 18 Tf 72 700 Td ({text}) Tj ET".encode()
    objs = [b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
            b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"\nendstream", b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
    out, offsets = bytearray(b"%PDF-1.4\n"), []
    for i, o in enumerate(objs, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % i + o + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1) + b"".join(b"%010d 00000 n \n" % x for x in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, xref)
    open(path, "wb").write(out)


async def set_files(s, label, paths):
    """What the file chooser of the page does: give the hidden input `label` the files."""
    doc = await s.page.send("DOM.getDocument", depth=1)
    node = await s.page.send("DOM.querySelector", nodeId=doc["root"]["nodeId"], selector=f'input[aria-label="{label}"]')
    await s.page.send("DOM.setFileInputFiles", nodeId=node["nodeId"], files=paths)


async def chat_page(s, title):
    """A new conversation, open in the window."""
    sid = s.session(title)
    await s.open(f"/chat/{sid}")
    await s.sees(title)
    return sid


async def chat_pictures_pdf(s):
    s.api("PUT", "/api/providers/custom", {"models": [{"id": "fake-chat", "config": {"supportsImage": True}}]})
    png, pdf = os.path.join(s.work, "shot.png"), os.path.join(s.work, "report.pdf")
    live_lib.make_png(png, 320, 200)
    make_pdf(pdf, "Quarterly walk report 4711")
    await s.fake_ocr("Quarterly walk report 4711")
    try:
        return await _pictures_pdf(s, png, pdf)
    finally:
        await s.restart(KAGENT_FAKE_OCR=None)


async def _pictures_pdf(s, png, pdf):
    await chat_page(s, "pictures and pdf")
    s.model.say("what is in these", "A gradient picture and a report numbered 4711.")
    await set_files(s, "Attach images", [png])
    await set_files(s, "Attach PDFs", [pdf])
    await s.page.until("document.querySelectorAll('.composer img, .chip img, img[src^=blob]').length > 0", "the picture in the message box")
    await s.sees("report.pdf")
    await s.send("what is in these?")
    await s.sees("a gradient picture and a report", seconds=30)
    sent = json.dumps(s.model.requests[-1])
    check("image_url" in sent, "the picture reached the model")
    check("Quarterly walk report 4711" in json.dumps(s.model.requests), "the PDF's text reached the model")
    await s.sees("report.pdf", "1 page")
    await s.click("report.pdf", "button, summary, [role=button]")
    await s.sees("quarterly walk report 4711")
    return "a picture and a PDF go with the message, the PDF is a card with its page and the text that was read"


async def context_view(s):
    await chat_page(s, "context view")
    s.model.say("one short", "Short answer one.")
    s.model.say("two short", "Short answer two.")
    await s.send("one short")
    await s.sees("short answer one")
    await s.send("two short")
    await s.sees("short answer two")
    await s.click("context:", "button")
    await s.sees("system prompt", "tools", "messages", "compact conversation")
    await s.shot("context-view-card")
    s.model.say("summar", "Summary of the walk conversation.")
    before = len(s.model.requests)
    await s.click("compact conversation", "button")
    await s.wait(lambda: len(s.model.requests) > before, "the summary request to the model", 20)
    await s.sees("compact", seconds=20)
    return "the ring opens a card with system prompt, tools, messages and cost, and Compact asks the model for a summary"


async def context_detail(s):
    await chat_page(s, "context detail")
    s.model.say("one short", "Short answer one.")
    await s.send("one short")
    await s.sees("short answer one")
    await s.click("context:", "button")
    await s.sees("system prompt", "free")
    await s.click("system prompt", "button")
    await s.sees("sizes of items are estimates")
    await s.shot("context-detail-card")
    return "the card opens a part into its items and shows the free room"


async def fork_edit(s):
    sid = await chat_page(s, "fork and edit")
    s.model.say("first question", "First answer.")
    s.model.say("changed question", "Changed answer.")
    await s.send("first question")
    await s.sees("first answer")
    await s.page.js("[...document.querySelectorAll('button')].filter(b => b.textContent.trim() === 'Fork from here' || b.getAttribute('aria-label') === 'Fork from here').at(-1).click()")
    await s.page.until("!!document.querySelector('[role=dialog]')", "the name dialog")
    await s.click("Fork", "[role=dialog] button")
    await s.wait(lambda: len([x for x in s.api("GET", "/api/sessions")["sessions"] if x["title"].startswith("fork and edit")]) == 2, "the new conversation")
    await s.sees("first answer", "forked from")
    await s.open(f"/chat/{sid}")
    await s.click("Edit", "button.msg-action")
    await s.page.until("document.querySelector('textarea').value.includes('first question')", "the message back in the box")
    await s.send("changed question")
    await s.page.until("!!document.querySelector('[role=dialog]')", "the name dialog of the edited talk")
    await s.click("Continue", "[role=dialog] button")
    await s.sees("changed answer", seconds=25)
    old = json.dumps(s.api("GET", f"/api/sessions/{sid}")["messages"])
    check("first question" in old and "changed question" not in old, "the old conversation is kept as it was")
    others = [x["id"] for x in s.api("GET", "/api/sessions")["sessions"] if x["id"] != sid]
    check(any("changed question" in json.dumps(s.api("GET", f"/api/sessions/{i}")["messages"]) for i in others), "the changed message went on in another conversation")
    return "Fork from here makes a linked conversation, Edit puts the message back and the old one is kept"


async def import_sessions(s):
    home = os.path.join(s.home, "home")
    cwd = os.path.join(s.work, "old-project")
    os.makedirs(cwd, exist_ok=True)
    folder = os.path.join(home, ".claude", "projects", cwd.replace("/", "-").replace(".", "-"))
    os.makedirs(folder, exist_ok=True)
    sid = str(uuid.uuid4())
    rec = lambda t, content, when: {"type": t, "message": {"role": t, "content": content}, "cwd": cwd, "sessionId": sid, "timestamp": when}
    lines = [{"type": "ai-title", "aiTitle": "An old walk session", "sessionId": sid},
             rec("user", "please list the old files", "2026-12-20T10:00:00Z"),
             rec("assistant", [{"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls"}}], "2026-12-20T10:00:05Z"),
             rec("user", [{"type": "tool_result", "tool_use_id": "t1", "content": "a.txt"}], "2026-12-20T10:00:06Z"),
             rec("assistant", [{"type": "text", "text": "There is a.txt in it."}], "2026-12-20T10:00:09Z")]
    with open(os.path.join(folder, sid + ".jsonl"), "w") as f:
        f.write("".join(json.dumps(x) + "\n" for x in lines))
    await s.settings("import")
    await s.sees("claude code", "1 session", seconds=20)
    await s.click("Continue", "button")
    await s.click("Preview", "button", seconds=20)
    await s.sees("old-project", seconds=20)
    await s.click("Import", "button.primary", seconds=20)
    got = await s.wait(lambda: [x for x in s.api("GET", "/api/sessions")["sessions"] if x["title"] == "An old walk session"], "the imported conversation", 30)
    await s.open(f"/chat/{got[0]['id']}")
    await s.sees("please list the old files", "there is a.txt", "tool call")
    check(not s.model.seen("please list the old files"), "nothing of it was sent to a model")
    return "found in Settings -> Import, previewed, imported as a conversation with its tool call as text"


async def memory_tree(s):
    s.model.tool("remember the walk fact", "memory_save", {"name": "walk-fact", "content": "The walk likes blue [[walk-link]] things.", "description": "walk fact", "type": "user"}, "Saved it.")
    s.model.tool("remember the second", "memory_save", {"name": "walk-link", "content": "The second walk fact.", "description": "second", "type": "user"}, "Saved too.")
    s.api("PUT", "/api/settings", {"memory": {"enabled": True}})
    await chat_page(s, "memory")
    await s.send("remember the walk fact")
    await s.click("Allow once", "button", seconds=20)
    await s.sees("saved it", seconds=20)
    await s.send("remember the second one")
    await s.click("Allow once", "button", seconds=20)
    await s.sees("saved too", seconds=20)
    await s.settings("memory")
    await s.sees("needs review")
    await s.click("Needs review", "button")
    await s.sees("walk-fact")
    await s.click("walk-fact", "button, a, [role=treeitem]")
    await s.sees("the walk likes blue")
    await s.click("walk-link", "button, a")
    await s.sees("the second walk fact")
    await s.sees("edit", "forget", "delete")
    return "what the agent wrote is under Needs review, a link opens the memory it names, Edit, Forget and Delete are there"


async def projects(s):
    folder = os.path.join(s.work, "walk-app")
    os.makedirs(folder, exist_ok=True)
    await s.settings("projects")
    await s.fill('input[aria-label="Folder to add"]', folder)
    await s.click("Add folder", "button")
    await s.wait(lambda: any(p["path"] == folder for p in s.api("GET", "/api/projects")["added"]), "the project to be added")
    await s.click("walk-app", "button, [role=option], a, li")
    await s.sees("coding agent", "note")
    sid = s.session("in walk-app", project=folder)
    await s.open(f"/chat/{sid}")
    await s.click("Projects", "button")
    await s.sees("walk-app", "in walk-app")
    return "a folder is added in Settings -> Projects with agent and note, and the side menu groups its conversation under it"


def _zip(path, parts):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, body in parts.items():
            z.writestr(name, '<?xml version="1.0" encoding="UTF-8"?>' + body)


def make_xlsx(path):
    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    cell = lambda ref, text: f'<c r="{ref}" t="inlineStr"><is><t>{text}</t></is></c>'
    sheet = lambda rows: f"<worksheet {ns}><sheetData>{rows}</sheetData></worksheet>"
    _zip(path, {
        "[Content_Types].xml": '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>',
        "_rels/.rels": f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'<workbook {ns}><sheets><sheet name="Budget" sheetId="1" r:id="rId1"/><sheet name="Secret" sheetId="2" state="hidden" r:id="rId2"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/worksheet" Target="worksheets/sheet2.xml"/></Relationships>',
        "xl/worksheets/sheet1.xml": sheet(f'<row r="1">{cell("A1", "rent")}<c r="B1"><f>2+2</f><v>900</v></c></row>'),
        "xl/worksheets/sheet2.xml": sheet(f'<row r="1">{cell("A1", "hiddennumber")}</row>'),
    })


async def read_sheets_slides(s):
    path = os.path.join(s.home, "home", "budget.xlsx")
    make_xlsx(path)
    s.model.tool("read my budget", "read_text", {"image": {"file": path}}, "I read your budget spreadsheet.")
    await chat_page(s, "sheets")
    await s.send("read my budget spreadsheet")
    await s.sees("i read your budget", seconds=25)
    results = [m["content"] for r in s.model.requests for m in r["messages"] if m.get("role") == "tool" and "rent" in str(m.get("content"))]
    check(results, "the model got the text of the sheet")
    text = str(results[-1]).lower()
    for word in ("workbook", "budget", "secret", "hidden", "900"):
        check(word in text, f"the read says {word!r}: {text[:300]}")
    check("2+2" not in text, "the formula is not run or shown as a value")
    return "read_text of an xlsx starts with its kind and sheets, labels the hidden sheet and gives stored values"


WALKS = {"chat-pictures-pdf": chat_pictures_pdf, "context-view": context_view, "context-detail": context_detail, "fork-edit": fork_edit, "import-sessions": import_sessions,
         "memory-tree": memory_tree, "projects": projects, "read-sheets-slides": read_sheets_slides}
