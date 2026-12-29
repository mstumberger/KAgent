"""The mock of the routes of the training datasets from the Hugging Face Hub (docs/specs/datasets.md section 11) for scripts/test-training-hub-web.py,
and of the little of `/api/training` the Training page needs to draw. Every route is answered here, never by a daemon, and nothing reaches the
Hub or the viewer: the fixtures are written from the documentation and the daemon's routes as built, "from documentation, not recorded".
Registering the routes happens on import."""
import json
import re
import time
import picker_web_lib as lib

SOURCE = "from documentation, not recorded"
HOSTILE = "<img src=x onerror=alert(1)>"
REV = "a1b2c3d4" * 5
GATED_TEXT = "acme/gated is gated or private: accept its terms on https://huggingface.co/datasets/acme/gated in your browser, then paste a Hugging Face token in Settings -> Models -> Download models"
LIMITED = {"error": {"code": "rate_limited", "message": "the Hub's rate limit for api requests is used up: try again in 120 s"}, "waitS": 120, "bucket": "api"}
LIMITS = {"maxFiles": 64, "maxTotalGb": 20, "warnGb": 2, "maxFileGb": 5}
MB, GB = 1024 ** 2, 1024 ** 3
S = {"items": [], "list_reads": 0, "created": 0, "step": 0, "list_times": []}


def file(path, size, kind="data", config=None, split=None, fmt="parquet"):
    return {"path": path, "size": size, "sha256": "ab" * 32, "blob": None, "format": fmt, "config": config, "split": split}


def card(**kw):
    c = {"prettyName": "Rust tasks", "licence": ["mit"], "licenceName": None, "licenceLink": None, "languages": ["en"], "tasks": ["text-generation"], "sizeCategories": ["1K<n<10K"], "tags": ["rust"], "gated": "no", "private": False}
    c.update(kw)
    return c


def viewer(**kw):
    v = {"state": "ok", "reason": None, "retryAfterS": None, "splits": [{"config": "default", "split": "train", "rows": 5400, "bytesParquet": 12 * MB, "columns": 4}], "features": [{"name": n, "kind": "string"} for n in ("instruction", "solution", "tests", "explanation")], "partial": False}
    v.update(kw)
    return v


def cell(text, cut=False):
    return {"text": text, "cut": cut}


ROWS = {"config": "default", "split": "train", "columns": ["instruction", "solution"], "truncated": False,
        "rows": [[cell("Write a function that adds two numbers."), cell("fn add(a: i32, b: i32) -> i32 { a + b }")],
                 [cell(HOSTILE), cell("x" * 2000, True)],
                 [cell("reversed \\u{202e}txet\\u{202c} and a bell \\u{0007} in the text"), cell("<script>alert(1)</script>")]]}


def preview(repo="acme/rust-tasks", **kw):
    p = {"previewId": "0123456789abcdef", "url": f"https://huggingface.co/datasets/{repo}", "repo": repo, "revision": REV, "gatedText": None, "card": card(),
         "readme": {"text": "# Rust tasks\n\nSmall tasks with tests. <b>not bold</b>", "cut": False}, "viewer": viewer(), "firstRows": ROWS, "rowsReason": None,
         "repoFiles": {"files": [file("data/train-00000.parquet", 12 * MB, config="default", split="train"), file("data/train-00001.parquet", 3 * GB, config="default", split="train"), file("extra/notes.jsonl", 40 * 1024, fmt="jsonl")], "totalBytes": 12 * MB + 3 * GB + 40960},
         "parquetFiles": {"files": [file("default/train/0000.parquet", 11 * MB, config="default", split="train")], "totalBytes": 11 * MB},
         "notOffered": [{"path": "loader.py", "size": 3000, "reason": "a program: KAgent never runs anything from a dataset"},
                        {"path": "weights.pkl", "size": 90 * MB, "reason": "may hold a pickle: KAgent never unpickles"},
                        {"path": HOSTILE + ".csv", "size": 10, "reason": "not a format KAgent reads (Parquet, JSON Lines, JSON); the converted Parquet may hold it"}],
         "notOfferedCount": 3, "listingCut": False, "mappingGuess": {"instruction": "instruction", "solution": "solution", "tests": "tests", "explanation": None}, "freeBytes": 40 * GB, "modelsDir": "/home/me/models", "viewerCalls": 6}
    p.update(kw)
    return p


def fixtures():
    hostile = preview("acme/hostile", previewId="6666666666666666", card=card(prettyName=HOSTILE + "\u202e", licence=[HOSTILE], licenceName="L" * 400, licenceLink="javascript:alert(1)"),
                      url="https://evil.example/" + "u" * 300 + "<b>", readme={"text": HOSTILE + "\n" + "R" * 5000, "cut": True},
                      repoFiles={"files": [file("data/" + "n" * 200 + ".parquet", 12 * MB, config="c" * 120, split="s")], "totalBytes": 12 * MB},
                      viewer=viewer(features=[{"name": HOSTILE, "kind": "string"}, {"name": "solution", "kind": "string"}], splits=[{"config": "default", "split": "train", "rows": 10, "bytesParquet": 1000, "columns": 2}]),
                      mappingGuess={"instruction": HOSTILE, "solution": "solution", "tests": None, "explanation": None},
                      notOffered=[{"path": HOSTILE + "\\u{202e}" + "p" * 300, "size": 5, "reason": HOSTILE + " reason " + "r" * 300}], notOfferedCount=1)
    plain = preview("acme/plain", card=card(licence=[], licenceName=None), parquetFiles=None, previewId="1111111111111111", readme=None,
                    viewer=viewer(partial=True, splits=[{"config": "default", "split": "train", "rows": 5400, "bytesParquet": 12 * MB, "columns": 4}, {"config": "default", "split": "test", "rows": 600, "bytesParquet": MB, "columns": 4}, {"config": "default", "split": "empty", "rows": 1, "bytesParquet": 1, "columns": 4}]))
    noviewer = preview("acme/noviewer", viewer=viewer(state="none", reason="the viewer has no answer: this dataset has no preview (<b>x</b>)", splits=[], features=[]), firstRows=None, rowsReason=None,
                       previewId="2222222222222222", mappingGuess={"instruction": "instruction", "solution": "solution", "tests": None, "explanation": None})
    pending = preview("acme/pending", viewer=viewer(state="pending", reason="the viewer is still making it", retryAfterS=30, splits=[], features=[]), firstRows=None, previewId="3333333333333333")
    gated = preview("acme/gated", gatedText=GATED_TEXT, card=card(gated="manual"), previewId="4444444444444444")
    refuse = preview("acme/refuse", previewId="5555555555555555")
    return {"acme/rust-tasks": preview(), "acme/hostile": hostile, "acme/plain": plain, "acme/noviewer": noviewer, "acme/pending": pending, "acme/gated": gated, "acme/refuse": refuse}


def item(key="hd-0a1b2c3d", repo="acme/rust-tasks", state="downloading", files=None, **kw):
    it = {"key": key, "repo": repo, "revision": REV, "source": "repo", "folder": f"/home/me/models/kagent/datasets/{repo}/a1b2c3d4e5f6-repo", "files": files if files is not None else [file_state("data/train-00000.parquet", 100 * MB, 25 * MB, "downloading")],
          "mapping": {"instruction": "instruction", "solution": "solution", "tests": None, "explanation": None}, "cardLicence": ["mit"], "licence": None, "state": state, "error": None,
          "rows": None, "dropped": None, "datasetId": None, "note": None, "createdAt": "2026-12-24T07:00:00Z"}
    it.update(kw)
    return it


def file_state(path, size, done, state, kind="data"):
    return {"path": path, "kind": kind, "size": size, "doneBytes": done, "state": state, "downloadId": "dl-" + re.sub(r"\W", "", path)[:20]}


def reset(items=None):
    S.update(items=list(items or []), list_reads=0, created=0, step=0, list_times=[], fixtures=fixtures(), progress=False)


def listing():
    S["list_reads"] += 1
    S["list_times"].append(time.time())
    if S["progress"]:
        S["step"] += 1
        for it in S["items"]:
            if it["state"] == "downloading":
                for f in it["files"]:
                    f["doneBytes"] = min(f["size"], f["doneBytes"] + f["size"] // 2)
                    f["state"] = "done" if f["doneBytes"] >= f["size"] else "downloading"
                if all(f["state"] == "done" for f in it["files"]):
                    it["state"] = "preparing"
            elif it["state"] == "preparing":
                it.update(state="ready", rows=1234, dropped=5, licence="MIT", datasetId="d-1", note="prepared the first 1234 rows (cut at the row budget)")
    return {"items": S["items"], "limits": LIMITS}


def err(status, code, message):
    return status, {"error": {"code": code, "message": message}}


def preview_route(method, path, body):
    if path == "/api/training/hub/preview/rows":
        p = next((x for x in S["fixtures"].values() if x["previewId"] == body["previewId"]), None)
        if not p:
            return err(404, "not_found", "this preview has expired: look at it again")
        if body["split"] == "empty":
            return 200, {"viewer": viewer(state="none", reason="the viewer has no rows for this split")}
        if body["split"] == "test":
            return 200, dict(ROWS, split="test", rows=[[cell("a test row"), cell("fn t() {}")]])
        return 200, ROWS
    repo = (body or {}).get("repo", "")
    m = re.match(r"^(?:https://huggingface\.co/datasets/)?([\w.-]+/[\w.-]+)$", repo)
    if not m:
        return err(400, "invalid_input", f"\"{repo}\" is not a dataset id (author/name)")
    name = m.group(1)
    if name.startswith("limited/"):
        return 429, LIMITED
    if name.startswith("missing/"):
        return err(404, "not_found", f"the Hub has no dataset {name}, or it is private (the Hub answers the same for both)")
    if name.startswith("down/"):
        return err(502, "upstream", "the Hub could not be reached: connection refused")
    p = S["fixtures"].get(name)
    if not p:
        return err(404, "not_found", f"the Hub has no dataset {name}, or it is private (the Hub answers the same for both)")
    return 200, p


def offered(p, source):
    view = p["parquetFiles"] if source == "parquet" and p["parquetFiles"] else p["repoFiles"]
    return {f["path"] for f in view["files"]}


def download(body):
    if set(body) != {"previewId", "source", "files", "mapping", "licenceRead"}:
        return err(400, "invalid_input", f"not a request of this route: keys {sorted(body)}")
    p = next((x for x in S["fixtures"].values() if x["previewId"] == body["previewId"]), None)
    if not p:
        return err(404, "not_found", "this preview has expired: look at it again")
    if body["licenceRead"] is not True:
        return err(400, "invalid_input", "tick that you have read the licence")
    if p["repo"] == "acme/refuse":
        return err(400, "invalid_input", f"{body['files'][0]} is not offered: a program: KAgent never runs anything from a dataset")
    for f in body["files"]:
        if f not in offered(p, body["source"]):
            return err(400, "invalid_input", f"{f} is not in the listing")
    S["created"] += 1
    files = [file_state(f, 100 * MB, 0, "queued") for f in body["files"]] + [file_state("README.md", 4096, 0, "queued", "card")]
    it = item(key=f"hd-{S['created']:08x}", repo=p["repo"], source=body["source"], files=files, mapping=dict({"tests": None, "explanation": None}, **body["mapping"]))
    S["items"].insert(0, it)
    return 202, {"item": it}


def hub_route(method, path, body):
    m = re.match(r"^/api/local-models/downloads/([^/]+)/(pause|resume)$", path)
    if m:
        lib.CALLS.append(f"{method} {path}")
        for it in S["items"]:
            for f in it["files"]:
                if f["downloadId"] == m.group(1):
                    f["state"] = "downloading"
        return 204, b""
    if not path.startswith("/api/training/hub/"):
        return None
    lib.CALLS.append(f"{method} {path}" + (f" {json.dumps(body, sort_keys=True)}" if body else ""))
    if path.startswith("/api/training/hub/preview"):
        return preview_route(method, path, body)
    if path == "/api/training/hub/datasets" and method == "GET":
        return 200, listing()
    if path == "/api/training/hub/datasets" and method == "POST":
        return download(body)
    m = re.match(r"^/api/training/hub/datasets/([^/]+)(?:/(\w+))?$", path)
    if not m:
        return None
    key, action = m.groups()
    it = next((x for x in S["items"] if x["key"] == key), None)
    if not it:
        return err(404, "not_found", "no such dataset")
    if action == "cancel":
        it["state"] = "cancelled"
        return 204, b""
    if action == "prepare":
        it.update(state="preparing", error=None)
        return 202, {"key": key}
    if method == "DELETE":
        S["items"].remove(it)
        return 200, {"leftInPlace": ["notes-of-the-owner.txt", HOSTILE + ".txt"]}
    return None


def overview():
    return {"settings": {"defaultTeacher": "", "windowFrom": "23:00", "windowTo": "07:00", "requireClippy": True, "maxFileKb": 64, "allowUnknownLicence": False},
            "window": {"from": "23:00", "to": "07:00"},
            "validator": {"available": True, "sandbox": {"mechanism": "bwrap", "scope": True, "tried": [], "missing": None}, "cargo": {"path": "/home/me/.cargo/bin/cargo", "clippy": True}, "cargoMissing": None, "requireClippy": True},
            "taxonomy": {"language": "rust", "label": "Rust", "concepts": [{"id": "c1", "name": "concept 1", "group": "core"}], "taskTypes": [{"id": "a", "testable": True}], "difficulties": ["easy"], "domains": 1},
            "students": [], "env": {"state": "ready", "packages": ["unsloth"], "from": ["pypi.org"], "sizeGb": 8, "error": None, "tail": [], "needs": "Python 3"},
            "card": {"loaded": [], "vramTotalMb": 12288, "vramFreeMb": 11000, "now": "2026-12-24T14:00:00+01:00", "inWindow": False}, "runs": [], "going": None}


def training_route(method, path, body):
    if path == "/api/training" and method == "GET":
        return 200, overview()
    if path == "/api/settings" and method == "GET":
        return None
    return None


lib.ROUTES.append(hub_route)
lib.ROUTES.append(training_route)
reset()
