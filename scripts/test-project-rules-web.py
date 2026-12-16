#!/usr/bin/env python3
"""routes.md section 12.8: Settings, Project rules, in headless Chrome against the mocked API (picker_web_lib.py, `rule_views` and `projects` of
`reset`). The checks are in project_rules_web.py. Dark and light, 1200x820 and 340x620. Screenshots go to /tmp/kagent-v003-project-rules-shots/.
Run from the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`)."""
import tempfile
import asyncio, sys
from picker_web_lib import Env, report
from project_rules_web import rule_page_checks


async def main():
    results = {}
    async with Env("kagent-project-rules", tempfile.gettempdir() + "/kagent-v003-project-rules-shots") as env:
        for w, h in ((1200, 820), (340, 620)):
            await env.size(w, h)
            for theme in ("dark", "light"):
                await rule_page_checks(env, results, theme, w, h)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
