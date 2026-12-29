#!/usr/bin/env python3
"""The Network view and Settings -> Network (network-guard.md sections 14 and 21, ui-settings.md section 23; stages N4 and N6), in headless Chrome against a mock.

The mock and the page driver are picker_web_lib.py; this suite adds the `/api/net` and `/api/netguard` routes (its `ROUTES` hook) and runs with the
stand-in for the daemon (KAGENT_TEST_STUB=1), so no daemon, no router and no network are touched. Three states of the router (not set up, unreachable,
reachable), plain text, a cut table, 5000 rows, refresh that stops, the router form and its old links. Dark at 1200x820 (layout and colour in both themes) and 360x740;
the owner's buttons, the confirm sheet, undo and the switch (N6) are in `actions`, the Lockdown and DNS cards (N8, N9) in network_guard_web.py, the capture card (N10) in network_capture_web.py; screenshots go to /tmp/kagent-n6-shots/ (or $KAGENT_SHOTS). Run from the repo root with KAGENT_DIST set to a build of web/ and the port variables:
  KAGENT_TEST_STUB=1 KAGENT_TEST_PORT=18861 KAGENT_TEST_CDP=9361 python3 scripts/test-network-web.py"""
import asyncio, os, sys
os.environ.setdefault("KAGENT_TEST_STUB", "1")
import picker_web_lib as lib
from picker_web_lib import Env, report
import network_guard_web as ng  # the Lockdown and DNS cards (N8, N9)
import network_capture_web as nc  # the capture card (N10)
from network_web_lib import DEVICES, no_overflow, open_net, route
from network_states_web import states, states_layout, reachable, reachable_layout, refresh_and_errors, settings
from network_actions_web import actions, actions_layout


lib.ROUTES.append(route)
ng.reset()


async def main():
    results = {}
    async with Env("kagent-network", os.environ.get("KAGENT_SHOTS", "/tmp/kagent-n6-shots"), settle=True) as env:
        # What does not depend on the theme or the size runs once, dark at 1200x820 (factory.md section 11.6). At 360x740 the `_layout` functions
        # open every state and sheet whose overflow is measured, and nothing else. Every overflow is measured in both themes (lib.in_themes).
        await states(env, results, "dark")
        await reachable(env, results, "dark", 1200, 820)
        await actions(env, results, "dark", 1200, 820)
        await ng.cards(env, results, "dark", 1200, 820, open_net, no_overflow, DEVICES)
        ng.reset()
        await nc.cards(env, results, "dark", 1200, 820, open_net, no_overflow)
        await refresh_and_errors(env, results, "dark")
        await settings(env, results, "dark")
        await states_layout(env, results, "dark", 360, 740)
        await reachable_layout(env, results, "dark", 360, 740)
        await actions_layout(env, results, "dark", 360, 740)
        await ng.layout(env, results, "dark", 360, 740, open_net, no_overflow, DEVICES)
        ng.reset()
        await nc.layout(env, results, "dark", 360, 740, open_net, no_overflow)
        errors = [e for e in env.page.errors if "502" not in e and not ("/api/netguard/" in e and ("400 (Bad" in e or "409" in e))]
        results["no console errors"] = not errors
        if errors:
            print("ERRORS", errors[:6])
    return report(results)


sys.exit(asyncio.run(main()))
