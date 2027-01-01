#!/usr/bin/env python3
"""The card "GPU and memory" of System, Overview and the button in the Machine card of Local models (docs/specs/resources.md section 4),
in headless Chrome against the mocked API (picker_web_lib.py). Dark and light at 1200x820, and 700x500; screenshots go to
/tmp/kagent-resources-shots/. Run from the repo root with KAGENT_DIST set to a build of web/ and the two port variables (KAGENT_TEST_PORT,
KAGENT_TEST_CDP)."""
import asyncio
import copy
import sys
import tempfile

import picker_web_lib as lib
from picker_web_lib import Env, report
from footprint_web_mock import route as footprint_route
from library_web_lib import HASH as LOCAL, build

HELD = [{"id": "router:8080:big-35b", "kind": "router", "name": "big-35b", "state": "loaded", "busy": False, "gpuMb": 20480, "ramMb": 5120, "swapMb": 205, "freeable": True, "why": None},
        {"id": "router:8080:small-3b", "kind": "router", "name": "small-3b", "state": "loaded", "busy": True, "gpuMb": 3072, "ramMb": None, "swapMb": 0, "freeable": True, "why": "a request is in flight"},
        {"id": "daemon", "kind": "daemon", "name": "KAgent's daemon", "state": "running", "busy": False, "gpuMb": 0, "ramMb": 90, "swapMb": 0, "freeable": False, "why": "the daemon itself"}]


def reading(held, gpu, swap, available):
    return {"gpus": [{"index": 0, "name": "NVIDIA RTX 4090", "usedMb": gpu, "totalMb": 24576}], "memory": {"availableMb": available, "swapUsedMb": swap, "swapTotalMb": 8192},
            "held": held, "others": {"gpuMb": 512, "swapMb": 1024}}


BEFORE = reading(HELD, 24064, 1229, 20000)
ASKED = []


def route(method, path, body):
    if path == "/api/resources" and method == "GET":
        ASKED.append("read")
        return 200, BEFORE
    if path == "/api/resources/free" and method == "POST":
        force = bool((body or {}).get("force"))
        ASKED.append(f"free {force}")
        after = reading(HELD[1:], 3584, 1024, 25837)
        freed = [{"name": "big-35b", "gpuMb": 20480, "ramMb": 5120, "swapMb": 205}]
        skipped = [] if force else [{"name": "small-3b", "why": "a request is in flight"}]
        return 200, {"freed": freed, "skipped": skipped, "failed": [], "before": copy.deepcopy(BEFORE), "after": after}
    return footprint_route(method, path, body)


async def checks(env, results, theme):
    page = env.page
    t = f"{theme} 1200x820"
    ASKED.clear()
    await env.size(1200, 820)
    await env.open(theme, hash="&view=system")
    await page.until("!!document.querySelector('.resources .fr-held')", "the GPU and memory card")
    text = "document.querySelector('.resources').textContent"
    results[f"{t}: the card shows the GPU, swap, what is held and the sum of other programs"] = await page.js(f"(() => {{ const s = {text}; return s.includes('NVIDIA RTX 4090') && s.includes('23.5 GB of 24.0 GB') && s.includes('Swap') && s.includes('big-35b') && s.includes('your router, loaded') && s.includes('Other programs'); }})()")
    results[f"{t}: a number that could not be read says unknown"] = await page.js("document.querySelectorAll('.fr-held tbody tr')[1].textContent.includes('unknown')")
    await asyncio.sleep(1.5)
    results[f"{t}: nothing polls"] = ASKED.count("read") == 1
    await page.js("document.querySelector('.resources .fr-free').click()")
    await page.until("!!document.querySelector('.resources .fr-result')", "the result")
    results[f"{t}: after a run it says what came back and what was skipped and why"] = await page.js("(() => { const s = document.querySelector('.fr-result').textContent; return s.includes('20.0 GB GPU') && s.includes('5.7 GB RAM') && s.includes('0.2 GB swap') && s.includes('Skipped small-3b: a request is in flight') && s.includes('belongs to other programs'); })()")
    results[f"{t}: the second button names what is interrupted"] = await page.js("document.querySelector('.fr-force').textContent === 'Interrupt and free small-3b'")
    await page.shot(f"card-{theme}")
    await page.js("document.querySelector('.fr-force').click()")
    await page.until("!document.querySelector('.fr-force')", "the forced run")
    results[f"{t}: one click frees without force, the second one with it"] = [a for a in ASKED if a != "read"] == ["free False", "free True"]
    await env.size(700, 500)
    results[f"{theme} 700x500: no horizontal scroll"] = await page.js("document.documentElement.scrollWidth <= innerWidth")
    await env.size(1200, 820)
    await env.open(theme, hash=LOCAL, ready=".ui-status-card", local=build())
    await page.until("!!document.querySelector('.fr-free')", "the button in the Machine card")
    results[f"{t}: the Machine card of Local models has the button"] = await page.js("document.querySelector('.fr-free').textContent === 'Free GPU and memory'")


async def run():
    results = {}
    lib.ROUTES.append(route)
    async with Env("resources", tempfile.gettempdir() + "/kagent-resources-shots") as env:
        for theme in ("dark", "light"):
            await checks(env, results, theme)
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(run()))
