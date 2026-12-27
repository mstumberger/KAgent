"""The network guard against a fake router on loopback: it is never a real router."""
from whats_new_live.fake_router import FakeRouter
from whats_new_live.harness import DAEMON_PORT, check


async def network_guard(s):
    router = FakeRouter(DAEMON_PORT + 4, s.work)
    try:
        await s.settings("network")
        await s.sees("mikrotik router", "read-only rest user")
        await s.fill("input[placeholder='192.168.88.1']", f"127.0.0.1:{router.port}")
        await s.fill(await s.label_field("User"), "walk-read")
        await s.fill("input[type=password]", "walk-" + "router-pass")
        await s.page.js("(() => { const c = [...document.querySelectorAll('label')].find(l => l.textContent.includes('HTTPS')).querySelector('input'); if (!c.checked) c.click(); })()")
        await s.click("Save and connect", "button")
        await s.wait(lambda: router.requests, "the daemon to read the router")
        await s.open("/network", ready="main")
        await s.sees("walk-laptop", "blocking", "off by default", seconds=30)
        check(not router.writes, "nothing is written to the router before blocking is allowed")
        await s.click("Allow blocking...", "button")
        await s.page.until("!!document.querySelector('[role=dialog], .ui-confirm')", "the confirmation of blocking", 8)
        await s.shot("network-guard-allow")
        await s.page.js("[...document.querySelectorAll('[role=dialog] button, .ui-confirm button')].filter(b => !/cancel/i.test(b.textContent)).at(-1).click()")
        await s.sees("blocking is on", seconds=15)
        await s.open("/network", ready="main")
        await s.sees("walk-laptop", seconds=30)
        await s.click("Quarantine", "button")
        await s.sees("quarantine walk-laptop for 1 hour", "the router ends it by itself")
        await s.shot("network-guard-card")
        check(not router.writes, "nothing is written before the card is approved")
        await s.click("Quarantine for 1 hour", "button")
        await s.wait(lambda: router.entries, "the entry on the router")
        entry = router.entries[0]
        check(entry.get("address") == "192.168.88.20" and entry.get("timeout") == "1h", f"the entry ends by itself: {entry}")
        await s.open("/network", ready="main")
        await s.sees("192.168.88.20", "release", seconds=20)
    finally:
        router.close()
    return "a fake router is connected over a pinned certificate, its devices show, blocking stays off until allowed, and an approved block carries its own end"


WALKS = {"network-guard": network_guard}
