"""The mock of the llama.cpp setup routes (local-models.md section 13F.9) for scripts/test-local-setup-web.py: every route is answered
here, never by a daemon. Registering the routes happens on import."""
import json
import picker_web_lib

# Setting llama.cpp up (local-models.md section 13F.9): every route is answered here, never by a daemon.
# The shape of the real dry run (runtime/plan.rs): `vramMb` comes from the daemon (the same function as the view), with `foreignHeldMb`,
# `graphicsFreeMb` and `loadTestNote`; the page shows what the daemon sends.
FOREIGN = {"pid": 4242, "program": "/models/bench/llama-server <img src=x onerror=alert(1)>", "ports": [8080], "unit": "llama-cpp-router.service", "scope": "user", "children": 1, "stop": "systemctl --user stop llama-cpp-router.service", "vramMb": 20700}
PLAN = {"tag": "b13435", "pinned": True, "digestNote": None, "backend": "cuda-12.8", "why": "the driver supports CUDA 13.0, older than 13.5", "stop": None,
        "assets": [{"name": "llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz", "size": 243208307, "sizeMb": 232, "sha256": "1d" * 32}, {"name": "cudart-llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz", "size": 594379621, "sizeMb": 567, "sha256": "9c" * 32}],
        "host": "github.com", "folder": "/d/llama/builds/b13435-cuda-12.8", "staging": "/d/llama/staging", "diskNeededMb": 2400, "diskFreeMb": 66000, "writes": [],
        "foreign": [FOREIGN], "foreignHeldMb": 20700, "graphicsFreeMb": 3000, "loadTestNote": "Another llama-server holds 20.2 GB of graphics memory and 2.9 GB are free now. KAgent leaves it alone. The install completes; the load test afterwards is skipped, and the report says so, when its model needs more than the free memory.", "foreignNote": "A llama-server that is not KAgent's is left alone: KAgent never stops, changes or asks it anything. Stop it yourself with the command shown.", "active": None, "planId": "pl1"}
NEWER = dict(PLAN, tag="b13638", pinned=False, digestNote="digest from GitHub, not pinned by KAgent", planId="pl2", active={"tag": "b13435", "backend": "cuda-12.8"})
RT = {"plan": PLAN, "view": None}


def rt_view(**kw):
    v = {"backend": "cuda-12.8", "why": "x", "stop": None, "active": None, "previous": None, "recordError": None, "source": None, "path": None, "folder": "/d/llama",
         "phase": "idle", "error": None, "report": None, "foreign": [FOREIGN], "units": []}
    v.update(kw)
    return v


RT["view"] = rt_view()


def runtime_route(method, path, body):
    if not path.startswith("/api/local-models/runtime"):
        return None
    picker_web_lib.CALLS.append(f"{method} {path}" + (f" {json.dumps(body)}" if body else ""))
    if path == "/api/local-models/runtime" and method == "GET":
        return 200, RT["view"]
    if path == "/api/local-models/runtime/setup" and method == "GET":
        # The suite's server strips the query from `path`; the whole request line is in PATHQ.
        return 200, (NEWER if "tag=newest" in picker_web_lib.PATHQ["v"] else RT["plan"])
    if path == "/api/local-models/runtime/setup" and method == "POST":
        return 202, b""
    if path == "/api/local-models/runtime/rollback":
        return 200, {"active": {"tag": "b13435", "backend": "cuda-12.8"}}
    return 204, b""


picker_web_lib.ROUTES.append(runtime_route)
