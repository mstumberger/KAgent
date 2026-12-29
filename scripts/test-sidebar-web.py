#!/usr/bin/env python3
"""S42: the left sidebar and the projects in headless Chrome against a mocked API.

A real kagentd (temporary KAGENT_HOME, a free port of its own, never 7878) answers everything except the session routes, the
projects and a few fields of GET /api/state, which the proxy of picker_web_lib.py mocks in memory.
Dark and light at 1200x820, then 700x500 (the drawer) and 340x460 (the widget); screenshots go to
/tmp/kagent-s42-shots/. Run from the repo root after `cargo build` and `npm run build` in web/."""
import tempfile
import asyncio, sys
from picker_web_lib import Env, report
import sidebar_web_lib  # registers the window routes of the daemon in the mock
from sidebar_menu_web import attach_checks, full_checks
from sidebar_prefs_web import drawer_checks, titlebar_checks, widget_checks
from sidebar_stop_web import stop_checks


async def main():
    results = {}
    async with Env("kagent-s42", tempfile.gettempdir() + "/kagent-s42-shots") as env:
        page = env.page
        init = {"id": None, "n": 0}

        await full_checks(env, results, init)
        await attach_checks(env, results, init)
        await drawer_checks(env, results, init)
        await titlebar_checks(env, results, init)
        await widget_checks(env, results, init)
        await stop_checks(env, results, init)
        # The 400s of the folder routes are the refusals the checks above asked for.
        errors = [e for e in page.errors if not ("400 (Bad Request)" in e and "/project" in e)]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
