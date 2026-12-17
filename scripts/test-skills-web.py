#!/usr/bin/env python3
"""Settings, Skills (skills.md section 13): a skill the agent wrote in a project shows that project on its row and in its detail,
with the sentence of what it means, and Make general asks first and then clears it (DELETE /api/skills/:name/project); a skill
without a project shows none; hostile text is text. In headless Chrome against the mocked API (picker_web_lib.py, `skills` of
`reset`). Dark and light at 1200x820, and 340x620 for the narrow layout. Screenshots go to /tmp/kagent-v003-skills-shots/. Run from
the repo root with KAGENT_DIST set to a build of web/ (`npx vite build --outDir <dir>`)."""
import tempfile
import asyncio, json, sys
from picker_web_lib import Env, calls, report

ACME = "/home/me/code/acme"
HOSTILE = "<img src=x onerror=window.__pwned=1>"
SECTION = "&view=settings&section=skills"


def skill(name, description, project=None, source="user"):
    v = {"name": name, "description": description, "source": source, "path": f"/home/me/.config/kagent/skills/{name}", "realPath": f"/home/me/.config/kagent/skills/{name}",
         "enabled": True, "shadowed": False, "sizeBytes": 120, "uses": 2, "symlink": False, "updatedAt": "2026-12-01T10:00:00Z", "body": f"# {name}\n\nThe steps."}
    if project:
        v["project"] = project
    return v


def cfg():
    return dict(skills=[skill("acme-crank", f"Turn the crank {HOSTILE}", ACME), skill("garden-water", "Water the garden at dusk")])


async def checks(env, results, theme, w, h):
    page = env.page
    t = f"{theme} {w}x{h}"
    await env.open(theme, hash=SECTION, **cfg())
    await page.until("document.querySelectorAll('.sk-row').length === 2", "the skills")
    rows = await page.js("[...document.querySelectorAll('.sk-row')].map(r => [r.querySelector('.sk-n').textContent, r.querySelector('.sk-project') ? r.querySelector('.sk-project').textContent.trim() + '|' + r.querySelector('.sk-project').title : ''])")
    by = dict(rows)
    results[f"{t}: the row of a skill written in a project names the project, with its folder as the title"] = by.get("acme-crank", "").startswith("acme|") and ACME in by.get("acme-crank", "")
    results[f"{t}: a skill without a project shows none"] = by.get("garden-water") == ""
    await page.js("[...document.querySelectorAll('.sk-select')].find(b => b.textContent.includes('acme-crank')).click()")
    await page.until("!!document.querySelector('[data-testid=sk-project]')", "the detail of acme-crank")
    fact = await page.js("document.querySelector('[data-testid=sk-project]').textContent")
    results[f"{t}: the detail says what the project means for the skill"] = "Written by the agent in project acme: it is used only in conversations whose models that project's rule allows." in fact
    results[f"{t}: markup in a description is text"] = await page.js("window.__pwned === undefined && document.querySelectorAll('.sk-detail img, .sk-row img').length === 0")
    results[f"{t}: the page fits the width"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await page.shot(f"skills-project-{theme}-{w}")
    # Make general asks first; Cancel changes nothing.
    await page.js("document.querySelector('.sk-general').click()")
    await page.until("[...document.querySelectorAll('button')].some(b => b.textContent.trim() === 'Make general' && !b.classList.contains('sk-general'))", "the question")
    question = await page.js("document.body.textContent")
    results[f"{t}: Make general says what it means before it does it"] = "Make acme-crank a general skill?" in question and "including models the rule of project acme does not allow" in question
    await page.shot(f"skills-general-ask-{theme}-{w}")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Cancel').click()")
    await asyncio.sleep(0.3)
    results[f"{t}: Cancel clears nothing"] = not any(c.startswith("DELETE /api/skills/acme-crank/project") for c in calls())
    await page.js("document.querySelector('.sk-general').click()")
    await page.until("[...document.querySelectorAll('button')].some(b => b.textContent.trim() === 'Make general' && !b.classList.contains('sk-general'))", "the question again")
    await page.js("[...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Make general' && !b.classList.contains('sk-general')).click()")
    await page.until("!document.querySelector('[data-testid=sk-project]')", "the project is gone from the detail")
    results[f"{t}: yes clears the project once, and the row and the detail no longer show it"] = [c for c in calls() if c.startswith("DELETE /api/skills/")] == ["DELETE /api/skills/acme-crank/project"] and await page.js("[...document.querySelectorAll('.sk-row')].every(r => !r.querySelector('.sk-project'))")
    unnamed = await page.js("[...document.querySelectorAll('.pv-detail button, .sk-row button')].filter(b => !(b.textContent.trim() || b.getAttribute('aria-label') || b.title)).length")
    results[f"{t}: every button has a name"] = unnamed == 0


async def main():
    results = {}
    async with Env("kagent-skills", tempfile.gettempdir() + "/kagent-v003-skills-shots") as env:
        for w, h in ((1200, 820), (340, 620)):
            await env.size(w, h)
            for theme in ("dark", "light"):
                await checks(env, results, theme, w, h)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


sys.exit(asyncio.run(main()))
