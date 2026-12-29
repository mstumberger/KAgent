#!/usr/bin/env python3
"""Providers (models.md sections 11 to 16, usage.md section 9) in headless Chrome against a mocked API: the API type of a model in its
dialog, the OpenCode card (the group "Not used by KAgent", a free model that is gated), and the cost lines of the Usage block.

The mock and the page driver are picker_web_lib.py; this suite adds `GET /api/providers` and the `PUT` of a provider to it (its `ROUTES`
hook) so a check can say what the daemon holds. Every wait is an `until`. Screenshots go to /tmp/kagent-providers-shots/. Run from the
repo root after a build of web/ (KAGENT_DIST=<dir> names a build elsewhere)."""
import tempfile
import asyncio, json, re, sys
import picker_web_lib as lib
import models_test_checks as mtc
from picker_web_lib import Env, calls, dd_set, dd_values, report

SHOTS = tempfile.gettempdir() + "/kagent-providers-shots"
HASH = "&view=settings&section=models"
STATE = {"providers": [], "puts": [], "embedding": {}, "settings_puts": [], "tests": []}


def config(**kw):
    base = {"enabled": True, "contextWindow": 128000, "maxOutputTokens": 8192, "supportsToolCall": True, "supportsImage": False, "reasoningLevels": [],
            "reasoningPatches": {}, "supportsLive": False, "supportsJsonSchema": False, "liveProtocol": None, "requestPatch": {}, "roles": ["chat"]}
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
# A memory written in a turn of a project whose rule refuses the embedding model (memory.md section 12): its project and its mark; the
# mark is the daemon's text and is shown as text.
NOT_EMBEDDED = "not embedded: project acme allows only local providers; the embedding model <b>m</b> is at OpenCode (https://x.example/v1). It is found by words only until an embedding model the rule allows is set."
RULED = {"name": "acme-build", "description": "how acme builds", "type": "project", "path": "/home/me/.config/kagent/memory/acme-build.md", "bytes": 40,
         "createdAt": "2026-12-01", "updatedAt": "2026-12-01", "source": "user", "reviewed": True, "project": "/home/me/code/acme", "notEmbedded": NOT_EMBEDDED, "withheld": 3,
         "content": "acme builds with make release"}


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


def test_route(method, path, body):
    """`POST /api/providers/:id/test`: a free model of OpenCode that answers (200) is unlocked, one that is refused (403) stays locked."""
    if method == "POST" and path == "/api/providers/opencode/test":
        STATE["tests"].append((body or {}).get("modelId"))
        p = next(p for p in STATE["providers"] if p["id"] == "opencode")
        m = next(m for m in p["models"] if m["id"] == body["modelId"])
        if m["id"] == "big-pickle":
            m["locked"] = False
            m["details"]["freeAnswered"] = True
            return 200, {"ok": True, "latencyMs": 80, "reply": "OK", "unlocked": True}
        return 200, {"ok": False, "latencyMs": 50, "error": {"code": "model_unavailable", "message": "free only inside OpenCode: this free model answers only from OpenCode's own client, other clients get HTTP 403"}}
    return None


lib.ROUTES.append(route)
lib.ROUTES.append(test_route)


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
    # The JSON schema switch (models.md section 4): off by default, saved as an override when switched on.
    await page.js("[...document.querySelectorAll('button')].find(b => b.getAttribute('aria-label') === 'Edit a-model').click()")
    await page.until("!!document.querySelector('.md-form')", "the dialog of a-model again")
    await page.js("document.querySelector('.md-advanced-toggle').click()")
    schema = "[...document.querySelectorAll('.md-toggle')].find(d => d.textContent.includes('JSON schema')).querySelector('input')"
    await page.until(f"!!{schema}", "the JSON schema switch")
    results[f"{t}: the JSON schema switch is off for a model that does not say"] = await page.js(f"{schema}.checked") is False
    await page.js(f"{schema}.click()")
    await page.js("document.querySelector('button.primary[type=submit]').click()")
    await page.until("document.querySelector('.md-form') === null", "the dialog closed after the schema switch")
    results[f"{t}: Save sends supportsJsonSchema as an override"] = STATE["puts"][-1]["models"][0]["config"].get("supportsJsonSchema") is True
    await page.shot(f"dialog-{theme}")


def details(kind="chat", **kw):
    return {"kind": kind, "free": False, "gated": False, **kw}


def opencode_provider():
    rows = [
        row("deepseek-v4-pro", api="openai-chat-completions", details=details(inputPrice=1.07, outputPrice=8.5), contextWindow=400000),
        row("big-pickle", api="openai-chat-completions", details=details(free=True, gated=True, inputPrice=0, outputPrice=0)),
        row("mimo-v2.6-flash-free", api="openai-chat-completions", details=details(free=True, gated=True, inputPrice=0, outputPrice=0)),
        row("text-embedding-3-small", roles=(), details=details("embedding", inputPrice=0.02, outputPrice=0)),
        row("jev-1.13", roles=(), details=details("decision", recommendedApi="systemone", inputPrice=0.042, outputPrice=0)),
        row("gpt-image-2.5-sunburst", roles=(), details=details("image", inputPrice=8, outputPrice=30)),
    ]
    for r in rows:
        r["locked"] = bool(r.get("details", {}).get("gated"))
        r["enabled"] = True
    return provider("opencode", "OpenCode", rows, base="https://opencode.ai/inference", template="opencode")


async def opencode_checks(env, results, theme):
    page = env.page
    t = theme
    STATE["tests"] = []
    await open_models(env, theme, [opencode_provider()])
    await page.until("document.querySelectorAll('.pv-model').length >= 4", "the rows of OpenCode")
    ids = "[...document.querySelectorAll('.pv-models > .pv-model-list > .pv-model .pv-model-id')].map(e => e.textContent)"
    results[f"{t}: the chat and embedding models are rows with a switch, the others are not"] = await page.js(ids) == ["deepseek-v4-pro", "big-pickle", "mimo-v2.6-flash-free", "text-embedding-3-small"]
    results[f"{t}: the group 'Not used by KAgent' holds the decision and image models, collapsed, with no switch"] = await page.js("(() => { const d = document.querySelector('.pv-notused'); return !!d && !d.open && d.textContent.includes('Not used by KAgent') && [...d.querySelectorAll('.pv-model-id')].map(e => e.textContent).join() === 'jev-1.13,gpt-image-2.5-sunburst' && d.querySelectorAll('input[type=checkbox], button').length === 0; })()")
    results[f"{t}: the count of enabled models leaves the unused rows out"] = "4 of 4 enabled" in await page.js("document.querySelector('.pv-models-head h4').textContent")
    results[f"{t}: a paid model shows its price"] = "$1.07 / $8.50" in await page.js("[...document.querySelectorAll('.pv-model')].find(r => r.textContent.includes('deepseek-v4-pro')).textContent")
    free = "[...document.querySelectorAll('.pv-model')].find(r => r.querySelector('.pv-model-id').textContent === 'big-pickle')"
    results[f"{t}: a free model has the badge and the reason it cannot be used"] = await page.js(f"(() => {{ const r = {free}; return r.textContent.includes('free') && !!r.querySelector('.pv-locked') && r.querySelector('.pv-locked').textContent === 'free only inside OpenCode'; }})()")
    results[f"{t}: an embedding model says so and has no Test"] = await page.js("(() => { const r = [...document.querySelectorAll('.pv-model')].find(r => r.querySelector('.pv-model-id').textContent === 'text-embedding-3-small'); return r.textContent.includes('embedding') && ![...r.querySelectorAll('button')].some(b => b.textContent === 'Test'); })()")
    await page.shot(f"opencode-card-{theme}")
    # A refusal (403) leaves it locked and says why, never "key".
    mimo = "[...document.querySelectorAll('.pv-model')].find(r => r.querySelector('.pv-model-id').textContent === 'mimo-v2.6-flash-free')"
    await page.js(f"[...{mimo}.querySelectorAll('button')].find(b => b.textContent === 'Test').click()")
    await page.until("document.body.innerText.includes('free only inside OpenCode: this free model answers only')", "the reason of the refusal")
    shown = await page.js("(() => { const t = document.body.innerText; const i = t.indexOf('free only inside OpenCode: this'); return t.slice(i, i + 200); })()")
    results[f"{t}: a refused test says free only inside OpenCode, not a bad key, and the row stays locked"] = await page.js(f"!!{mimo}.querySelector('.pv-locked')") and not re.search(r"api key|rejected", shown, re.I)
    if re.search(r"api key|rejected", shown, re.I):
        print("SHOWN", shown)
    # A 200 unlocks it, and the list is read again.
    await page.js(f"[...{free}.querySelectorAll('button')].find(b => b.textContent === 'Test').click()")
    await page.until(f"!{free}.querySelector('.pv-locked')", "the free model unlocked by the test")
    results[f"{t}: a test that answered 200 unlocks the model, and only that one"] = STATE["tests"] == ["mimo-v2.6-flash-free", "big-pickle"] and await page.js(f"!!{mimo}.querySelector('.pv-locked')")


async def chooser_checks(env, results, theme):
    page = env.page
    t = theme
    def view(mid, **kw):
        return dict(lib.model("opencode", "OpenCode", mid, free=kw.pop("free", False)), **kw)
    models = [view("deepseek-v4-pro", price={"input": 1.07, "output": 8.5}), view("big-pickle", free=True, locked=True, lockedReason="free only inside OpenCode", price={"input": 0, "output": 0}),
              view("cheap", price={"input": 0.004, "output": 0.2})]
    await env.open(theme, ready=".mm-trigger", models=models, default="opencode::deepseek-v4-pro", session={"model": None})
    await page.js("document.querySelector('.mm-trigger').click()")
    await page.until("!!document.querySelector('.mc')", "the chooser")
    await lib.in_themes(page, results, f"{t}: a locked free model is listed with its reason, dim", "(() => { const r = document.querySelector('.mc-model.locked'); return !!r && r.querySelector('.mc-lock').textContent === 'free only inside OpenCode' && !!r.querySelector('.mc-tag.free') && r.getAttribute('aria-disabled') === 'true' && getComputedStyle(r).opacity < 1; })()")
    results[f"{t}: the price of a paid model is on its row, a price below a cent as <$0.01"] = await page.js("[...document.querySelectorAll('.mc-price')].map(e => e.textContent)") == ["$1.07 / $8.50", "<$0.01 / $0.20"]
    await page.shot(f"chooser-locked-{theme}")
    before = len([c for c in calls() if "/model" in c])
    await page.js("document.querySelector('.mc-model.locked').click()")
    await page.js("document.querySelector('.mc-search input').focus()")
    await page.key("Enter", "Enter", 13)
    results[f"{t}: a locked model cannot be picked: the chooser stays open and nothing is saved"] = await page.js("!!document.querySelector('.mc')") and len([c for c in calls() if "/model" in c]) == before


TOTALS = {"requests": 12, "inputTokens": 30000, "outputTokens": 4000}


def usage_of(pid, name, limits=(), **kw):
    ls = list(limits)
    return dict({"id": pid, "name": name, "local": False, "limits": ls, "tightest": ls[0] if ls else None, "today": TOTALS, "month": {"requests": 340, "inputTokens": 900000, "outputTokens": 120000},
                 "models": [], "knownLimits": [], "checkedAt": None}, **kw)


async def credit_checks(env, results, theme):
    """The credit of an OpenRouter key is a limit in dollars from the provider (usage.md section 10)."""
    page = env.page
    t = theme
    credit = {"id": "credit", "name": "Credit", "used": 940, "total": 1000, "unit": "usd", "resetsAt": None, "source": "provider", "level": "nearlyOut"}
    await open_models(env, theme, [provider("openrouter", "OpenRouter", [row("a/b")], api="anthropic-messages", base="https://openrouter.ai/api")], usage={"providers": [usage_of("openrouter", "OpenRouter", [credit])]})
    await page.until("!!document.querySelector('.ub')", "the Usage block")
    results[f"{t}: a key's credit is a bar in dollars: $9.40 / $10.00, 94 %"] = await page.js("(() => { const l = document.querySelector('.ub .uc-limit[data-limit=credit]'); return !!l && l.querySelector('.uc-amount').textContent === '$9.40 / $10.00' && l.querySelector('.uc-pct').textContent === '94 %'; })()")
    results[f"{t}: it says it is a balance that does not reset, and that the provider said it"] = await page.js("(() => { const m = document.querySelector('.ub .uc-limit[data-limit=credit] .uc-meta').textContent; return m.includes('a balance: it does not reset') && m.includes('from the provider'); })()")
    await page.shot(f"credit-{theme}")


async def cost_checks(env, results, theme):
    """What the provider's answers said they cost: spent today and this month on the card and the block; a provider that said none shows none."""
    page = env.page
    t = theme
    limit = {"id": "allowance", "name": "Allowance", "used": 250, "total": 1000, "unit": "usd", "resetsAt": None, "source": "provider", "level": "fine"}
    spent = usage_of("gemini", "Google Gemini", [limit], billedFrom="allowance")
    spent["today"] = {**TOTALS, "costUsd": 0.4213}
    spent["month"] = {"requests": 340, "inputTokens": 900000, "outputTokens": 120000, "costUsd": 7.8}
    spent["models"] = [{"model": "gemini-3.8-flash", "today": {**TOTALS, "costUsd": 0.4213}, "month": {**spent["month"]}},
                       {"model": "gemini-3.8-pro", "today": {**TOTALS, "costUsd": 0.001}, "month": {**spent["month"], "costUsd": 0.0}}]
    quiet = usage_of("anthropic", "Anthropic", [])
    await env.open(theme, ready=".mm-trigger", usage={"providers": [spent, quiet]})
    await page.until("!!document.querySelector('.mm-trigger .ur')", "the ring")
    x, y = await page.center(".mm-trigger .ur")
    await page.mouse("mouseMoved", x, y)
    await page.until("!!document.querySelector('.ur-card')", "the card on hover")
    results[f"{t}: the card says what was spent today and this month, in dollars, and where it was billed"] = await page.js("document.querySelector('.ur-card .uc-spent').textContent") == "Spent today $0.42, this month $7.80 · billed from allowance"
    results[f"{t}: the allowance is a bar in dollars"] = await page.js("document.querySelector('.ur-card [data-limit=allowance] .uc-amount').textContent") == "$2.50 / $10.00"
    await page.shot(f"cost-card-{theme}")
    await open_models(env, theme, [provider("gemini", "Google Gemini", [row("gemini-3.8-flash"), row("gemini-3.8-pro")]), provider("anthropic", "Anthropic", [row("claude")])], usage={"providers": [spent, quiet]})
    await page.until("!!document.querySelector('.ub .uc-spent')", "the Usage block with its spent line")
    results[f"{t}: the Usage block has the same line"] = await page.js("document.querySelector('.ub .uc-spent').textContent") == "Spent today $0.42, this month $7.80 · billed from allowance"
    models = await page.js("[...document.querySelectorAll('.ub-models tbody tr')].map(r => [...r.querySelectorAll('td')].map(c => c.textContent).slice(1).join('|'))")
    results[f"{t}: per model the cost follows the counts: $0.42 / <$0.01 today, none shown where none"] = "$0.42" in models[0] and "<$0.01" in models[1] and "$0.00" in models[1]
    await page.shot(f"cost-block-{theme}")
    await page.js("[...document.querySelectorAll('.pv-nav-main')].find(b => b.textContent.includes('Anthropic')).click()")
    await page.until("!!document.querySelector('.ub') && document.querySelector('.ub').textContent.includes('No limit known')", "the block of the provider that reports no cost")
    results[f"{t}: a provider that reported no cost shows no spent line and no dollar sign"] = await page.js("!document.querySelector('.ub .uc-spent') && !document.querySelector('.ub').textContent.includes('$')")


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
    # A memory of a ruled project: its project on the row and in the detail, and why it has no vector.
    MEMORY["memories"] = [RULED]
    MEMORY["stats"] = {**MEMORY["stats"], "withheld": 3}
    STATE["embedding"] = {"model": "opencode::text-embedding-3-small", "known": True, "candidates": cand, "index": {"total": 1, "indexed": 0, "stale": 0, "refused": 1}}
    await env.open(theme, hash="&view=settings&section=memory", ready=".mem-row")
    row = await page.js("document.querySelector('.mem-row').textContent")
    results[f"{t}: a memory of a project shows the project and 'not embedded' on its row"] = "acme" in row and "not embedded" in row
    results[f"{t}: the embedding row counts the memories a rule keeps from the model"] = await page.js("[...document.querySelectorAll('.ui-row .hint')].some(h => h.textContent.includes('1 not embedded: their project') && h.textContent.includes('found by words'))")
    await page.js("document.querySelector('.mem-row').click()")
    await page.until("!!document.querySelector('.mem-not-embedded')", "the detail of the ruled memory")
    results[f"{t}: the detail names the project, with its folder as the title"] = await page.js("document.querySelector('.mem-project').textContent.startsWith('acme: written in a conversation of this project') && document.querySelector('.mem-project').title === '/home/me/code/acme'")
    results[f"{t}: the detail says why it is not embedded, as text"] = await page.js("document.querySelector('.mem-not-embedded').textContent") == NOT_EMBEDDED and await page.js("!document.querySelector('.mem-not-embedded b')")
    results[f"{t}: the detail says how often its project's rule kept it out of a conversation"] = (await page.js("document.querySelector('.mem-withheld').textContent")).startswith("Kept out of 3 conversation turns")
    results[f"{t}: the stats line counts what was withheld"] = await page.js("document.body.textContent.includes('Kept out of a conversation by a project\\'s rule 3 times')")
    await page.shot(f"memory-ruled-{theme}")
    MEMORY["memories"] = []
    MEMORY["stats"] = {**MEMORY["stats"], "withheld": 0}


async def main():
    results = {}
    async with Env("providers", SHOTS, settle=True) as env:
        # Once, in the dark theme: what depends on the theme is measured in both by lib.in_themes (factory.md section 11.6).
        await dialog_checks(env, results, "dark")
        await memory_checks(env, results, "dark")
        await opencode_checks(env, results, "dark")
        await chooser_checks(env, results, "dark")
        await credit_checks(env, results, "dark")
        await cost_checks(env, results, "dark")
        await mtc.toast_checks(env, results, "dark", sys.modules[__name__])
        await mtc.all_checks(env, results, "dark", sys.modules[__name__])
        errors = list(env.page.errors)
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:5])
    return report(results)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
