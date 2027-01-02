"""The showcase of Settings -> What's new (docs/specs/whats-new.md section 9): a picture of the happy flow of each v0.0.3 feature.

The scenes live in the other files of this folder, one per area group, each with a list SCENES of `scene(...)`. A scene opens the window
against the mock of picker_web_lib.py with the stand-in of the daemon (KAGENT_TEST_STUB=1: no daemon runs, nothing of the owner's is read,
port 7878 is never asked), in headless Chrome (muted, fake media devices), at 1000x680, runs its steps and is written to
web/public/whats-new/<name>.png, quantized to 256 colours. Everything shown is invented. A scene may borrow the routes of a UI suite
(`borrow`) as its `handlers`: they answer during that scene only. Run it through take-screenshots.py:

    (cd web && npx vite build --outDir <a temporary folder>)
    KAGENT_DIST=<that folder> python3 scripts/take-screenshots.py --showcase      (KAGENT_SHOTS=voice-talk-1,... takes only these)
"""
import asyncio, base64, importlib, json, os, shutil, sys, tempfile, types

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = os.path.dirname(HERE)
W, H = 1000, 680
OUT = os.path.join(os.getcwd(), "web", "public", "whats-new")
GROUPS = ["voice", "chat", "models", "local", "tickets", "holds", "work", "machine", "other", "about", "pushes"]
MAX_BYTES = 110 * 1024
CURRENT = {"routes": []}


def scene(name, expect, hash="", ready=None, query="", init=None, before=None, after=None, handlers=(), settings=None, clip=None, theme="dark", wait=0.6, sidebar=True, size=None, **cfg):
    """One picture: the stand-in's settings are the defaults with `settings` laid over them, `before()` runs, the window opens at `hash` with
    the mock set to `cfg`, the side menu is closed unless `sidebar`, `after(page)` runs, then `expect` must be on the page. `size` is this
    scene's own width and height (a board with six columns), else the run's."""
    return dict(name=name, expect=expect, hash=hash, ready=ready, query=query, init=init, before=before, after=after, handlers=list(handlers),
                settings=settings or {}, clip=clip, theme=theme, wait=wait, sidebar=sidebar, size=size, cfg=cfg)


def borrow(file):
    """(module, routes) of a UI suite in scripts/: what it adds to the mock's ROUTES (and a replaced `daemon`) is taken back at once and
    answers only during the scenes that name it."""
    import picker_web_lib as lib
    before, daemon = list(lib.ROUTES), lib.daemon
    path = os.path.join(SCRIPTS, file)
    lines = open(path, encoding="utf-8").read().splitlines()
    # The definitions of the suite only, never its run: a suite may end with an unguarded line that runs its main.
    while lines and (not lines[-1].strip() or lines[-1].startswith("sys.exit(asyncio.run(main()")):
        lines.pop()
    if any(l.startswith(("asyncio.run(", "sys.exit(")) for l in lines):
        raise SystemExit(f"{file}: a top-level line runs something; borrow only a suite whose last line is its run")
    mod = types.ModuleType("suite_" + file.replace("-", "_").removesuffix(".py"))
    mod.__file__ = path
    exec(compile("\n".join(lines) + "\n", path, "exec"), mod.__dict__)
    added = [r for r in lib.ROUTES if r not in before]
    lib.ROUTES[:] = before
    if lib.daemon is not daemon:
        replaced = lib.daemon
        lib.daemon = daemon
        added.append(lambda m, p, b: replaced(m, p, b) if p.startswith("/api/") else None)
    return mod, added


def route(method, path, body):
    for r in CURRENT["routes"]:
        out = r(method, path, body)
        if out:
            return out
    return None


def scenes(only):
    found = []
    for group in GROUPS:
        found += importlib.import_module(f"showcase.{group}").SCENES
    names = [s["name"] for s in found]
    if len(names) != len(set(names)):
        raise SystemExit(f"two scenes have one name: {sorted(n for n in names if names.count(n) > 1)}")
    return [s for s in found if not only or s["name"] in only]


def quantize(src, dst):
    """256 colours (Pillow, which take-screenshots.py already uses), so a picture stays far under the budget of whats_new_entries.py."""
    from PIL import Image
    Image.open(src).convert("RGB").quantize(colors=256, method=Image.Quantize.MEDIANCUT).save(dst, optimize=True)
    return os.path.getsize(dst)


async def run(only=frozenset(), found=None, size=(W, H), out=OUT, max_bytes=MAX_BYTES):
    """Take the scenes of the showcase, or `found` (the README's views, showcase/readme.py) at `size` into `out`."""
    os.environ.setdefault("KAGENT_TEST_STUB", "1")
    import picker_web_lib as lib
    from picker_web_lib import FAKE_LIVE, Env, report
    lib.ROUTES.insert(0, route)
    todo = scenes(only) if found is None else [x for x in found if not only or x["name"] in only]
    work = tempfile.mkdtemp(prefix="kagent-showcase-")
    results = {}
    try:
        async with Env("kagent-showcase", work + "/suite") as env:
            page = env.page
            for s in todo:
                CURRENT["routes"] = s["handlers"]
                page.errors.clear()
                await env.size(*(s["size"] or size))
                lib.STUB["settings"] = json.loads(json.dumps(lib.STUB_BASE))
                lib.merge(lib.STUB["settings"], json.loads(json.dumps(s["settings"])))
                try:
                    if s["before"]:
                        s["before"]()
                    await env.open(s["theme"], query=s["query"], hash=s["hash"], ready=s["ready"], init=FAKE_LIVE if s["init"] is None else s["init"], **s["cfg"])
                    if not s["sidebar"]:  # a wide view gets the whole width
                        await page.click("#sidebar-toggle")
                        await asyncio.sleep(0.4)
                    if s["after"]:
                        await s["after"](page)
                    await asyncio.sleep(s["wait"])
                    shown = bool(await page.js(f"document.body.innerText.includes({json.dumps(s['expect'])})"))
                except Exception as e:  # one broken scene is reported, the others still run
                    print(f"{s['name']}: {e}", file=sys.stderr)
                    shown = False
                args = dict(format="png")
                if s["clip"]:
                    args["clip"] = dict(x=s["clip"][0], y=s["clip"][1], width=s["clip"][2], height=s["clip"][3], scale=1)
                shot = await page.send("Page.captureScreenshot", **args)
                raw = f"{work}/{s['name']}.png"
                open(raw, "wb").write(base64.b64decode(shot["data"]))
                results[f"{s['name']}: {s['expect']}"] = shown
                results[f"{s['name']}: no page errors"] = not page.errors
                if page.errors:
                    print(f"{s['name']}: {page.errors[:5]}", file=sys.stderr)
                if os.environ.get("KAGENT_SHOWCASE_DEBUG"):  # a folder for the raw shots while a scene is written
                    shutil.copy(raw, os.environ["KAGENT_SHOWCASE_DEBUG"])
                if shown:
                    os.makedirs(out, exist_ok=True)
                    wrote = quantize(raw, f"{out}/{s['name']}.png")
                    results[f"{s['name']}: {wrote} bytes, at most {max_bytes}"] = wrote <= max_bytes
            CURRENT["routes"] = []
    finally:
        lib.ROUTES.remove(route)
        shutil.rmtree(work, ignore_errors=True)
    return report(results)
