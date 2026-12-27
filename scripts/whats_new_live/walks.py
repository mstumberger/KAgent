"""The walks of every area: each area file holds `WALKS`, {entry id: async walk(stack)}."""
import importlib

AREAS = ["voice", "chat", "models", "local", "tickets", "workflows", "window", "safety", "machine", "network", "days", "others"]


def registry():
    out = {}
    for name in AREAS:
        out.update(importlib.import_module(f"whats_new_live.{name}").WALKS)
    return out
