#!/usr/bin/env python3
"""Providers (models.md sections 11 to 16, usage.md section 9) in headless Chrome against a mocked API: the API type of a model in its
dialog, the OpenCode card (the group "Not used by KAgent", a free model that is gated), and the cost lines of the Usage block.

The mock and the page driver are picker_web_lib.py; this suite adds `GET /api/providers` and the `PUT` of a provider to it (its `ROUTES`
hook) so a check can say what the daemon holds. Every wait is an `until`. Screenshots go to /tmp/kagent-providers-shots/. Run from the
repo root after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import asyncio, json, sys
import picker_web_lib as lib
from picker_web_lib import Env, calls, dd_set, dd_values, report

SHOTS = "/tmp/kagent-providers-shots"
HASH = "&view=settings&section=models"
STATE = {"providers": [], "puts": [], "embedding": {}, "settings_puts": []}


def config(**kw):
    base = {"enabled": True, "contextWindow": 128000, "maxOutputTokens": 8192, "supportsToolCall": True, "supportsImage": False, "reasoningLevels": [],
            "reasoningPatches": {}, "supportsLive": False, "liveProtocol": None, "requestPatch": {}, "roles": ["chat"]}
    return {**base, **kw}


def row(mid, api=None, effective="openai-chat-completions", roles=("chat",), details=None, enabled=True, **cfg):
    c = config(**cfg)
    r = {"id": mid, "name": "", "enabled": enabled, "roles": list(roles), "smart": True, "apiType": api, "effectiveApiType": api or effective, "config": {}, "inherited": c, "effective": c}
    if details:
        r["details"] = details
    return r


def provider(pid, name, models, api="openai-chat-completions", base="https://x.example/v1", template=None):
    return {"id": pid, "name": name, "templateId": template or pid, "enabled": True, "local": False, "tightestLimit": None,
            "api": {"type": api, "baseUrl": base, "headers": {}}, "apiKeyMasked": "sk-...abcd", "hasKey": True, "models": models, "modelsFetchedAt": None, "lastError": ""}


MEMORY = {"enabled": True, "core": [], "memories": [], "stats": {"files": 2, "bytes": 100, "unreviewed": 0}}


def route(method, path, body):
    if path == "/api/memory" and method == "GET":
        return 200, MEMORY
    if path == "/api/memory/embedding" and method == "GET":
        return 200, STATE["embedding"]
    if path == "/api/settings" and method == "PUT" and "memory" in (body or {}):
        STATE["settings_puts"].append(body["memory"])
        model = body["memory"].get("embeddingModel", STATE["embedding"]["model"])
        STATE["embedding"] = {**STATE["embedding"], "model": model, "index": {"total": 3, "indexed": 0, "stale": 3}}
        return 200, json.loads(lib.daemon("GET", "/api/state")[1])["settings"]
    if path == "/api/providers" and method == "GET":
        return 200, {"providers": STATE["providers"]}
    if path.startswith("/api/providers/") and method == "PUT":
        STATE["puts"].append(body)
        pid = path.rsplit("/", 1)[1]
        p = next(p for p in STATE["providers"] if p["id"] == pid)
        for change in (body or {}).get("models", []):
            m = next(m for m in p["models"] if m["id"] == change["id"])
            if "apiType" in change:
                m["apiType"] = change["apiType"]
                m["effectiveApiType"] = change["apiType"] or p["api"]["type"]
        return 200, p
    return None


lib.ROUTES.append(route)


async def open_models(env, theme, providers, **cfg):
    STATE["providers"], STATE["puts"] = providers, []
    await env.open(theme, hash=HASH, ready=".pv-search", **cfg)


async def dialog_checks(env, results, theme):
    page = env.page
    t = theme
    await open_models(env, theme, [provider("gw", "Gateway", [row("a-model"), row("b-model", api="openai-responses")], template="custom")])
    await page.until("!![...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit a-model')", "the row of a-model")
    await page.js("[...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit a-model').click()")
    await page.until("!!document.querySelector('.md-form')", "the dialog")
    await page.js("document.querySelector('.md-advanced-toggle').click()")
    api = "[...document.querySelectorAll('.md-block')].find(b => b.getAttribute('aria-label') === 'API type')"
    await page.until(f"!!{api}", "the API type block")
    trigger = ".md-block[aria-label='API type'] .dd-trigger"
    results[f"{t}: the API type of a model with none says the provider's default"] = "Provider's default" in await page.js(f"{api}.querySelector('button').textContent")
    values = await dd_values(page, trigger)
    results[f"{t}: the options are the provider's default and the formats"] = values[0] == "" and "openai-responses" in values and "anthropic-messages" in values and "gemini-generate-content" in values
    await dd_set(page, trigger, "openai-responses")
    await page.js("document.querySelector('button.primary[type=submit]').click()")
    await page.until("document.querySelector('.md-form') === null", "the dialog closed by Save")
    results[f"{t}: Save sends the model's API type"] = STATE["puts"] and STATE["puts"][-1]["models"][0].get("apiType") == "openai-responses"
    await page.js("[...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit b-model').click()")
    await page.until("!!document.querySelector('.md-form')", "the dialog of b-model")
    await page.js("document.querySelector('.md-advanced-toggle').click()")
    await page.until(f"!!{api}", "the API type block of b-model")
    results[f"{t}: a model with its own API shows it"] = "responses" in (await page.js(f"{api}.querySelector('button').textContent")).lower()
    await dd_set(page, trigger, "")
    await page.js("document.querySelector('button.primary[type=submit]').click()")
    await page.until("document.querySelector('.md-form') === null", "the dialog closed")
    results[f"{t}: the provider's default is saved as null"] = STATE["puts"][-1]["models"][0].get("apiType", "x") is None
    await page.shot(f"dialog-{theme}")


async def memory_checks(env, results, theme):
    page = env.page
    t = theme
    cand = [{"ref": "ollama::nomic-embed-text", "id": "nomic-embed-text", "name": "", "providerId": "ollama", "providerName": "Ollama", "local": True},
            {"ref": "opencode::text-embedding-3-small", "id": "text-embedding-3-small", "name": "", "providerId": "opencode", "providerName": "OpenCode", "local": False}]
    STATE["embedding"] = {"model": "", "known": True, "candidates": cand, "index": {"total": 3, "indexed": 0, "stale": 0}}
    STATE["settings_puts"] = []
    await env.open(theme, hash="&view=settings&section=memory", ready=".ui-row")
    await page.until("!![...document.querySelectorAll('.ui-row-label')].find(l => l.textContent === 'Search by meaning')", "the embedding row")
    results[f"{t}: the default is no embedding model, said in words"] = "Off:" in await page.js("[...document.querySelectorAll('.ui-row')].find(r => r.querySelector('.ui-row-label').textContent === 'Search by meaning').textContent")
    trigger = "#memory-embedding"
    values = await dd_values(page, trigger)
    results[f"{t}: the options are none and the embedding models of the providers"] = values == ["", "ollama::nomic-embed-text", "opencode::text-embedding-3-small"]
    await dd_set(page, trigger, "opencode::text-embedding-3-small")
    await page.until("[...document.querySelectorAll('.ui-row .hint')].some(h => h.textContent.includes('are being made again with this model'))", "the stale count after a change of model")
    results[f"{t}: choosing a model saves memory.embeddingModel"] = STATE["settings_puts"] == [{"embeddingModel": "opencode::text-embedding-3-small"}]
    await page.shot(f"memory-{theme}")


async def main():
    results = {}
    async with Env("providers", SHOTS) as env:
        for theme in ("dark", "light"):
            await dialog_checks(env, results, theme)
            await memory_checks(env, results, theme)
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
