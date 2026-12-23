#!/usr/bin/env python3
"""Compare the embeddings of one model as Ollama makes them and as llama-server makes them (local-models.md section 13D.9).

KAgent keeps memory embeddings on Ollama until this comparison passes on the owner's machine: the stored vectors of the memory were
made by Ollama, and a router that makes different ones would make recall quietly worse. The owner runs Ollama and one llama-server
with the same GGUF file (the blob of the model in Ollama's store), then:

    python3 scripts/embed-compare.py --ollama http://127.0.0.1:11434 --model nomic-embed-text:latest \\
        --llama http://127.0.0.1:18999 --texts scripts/embed-compare/texts.txt

It prints the dimensions, the lowest and the median cosine between the two vectors of each text, and for each query whether its 5
nearest texts are the same, in the same order. It passes when the dimensions are equal, the lowest cosine is at least 0.999 and every query has the same
top 5; exit 0 then, 1 when it fails, 2 on a usage or connection error. Both addresses must be on this machine (loopback): the script
sends its texts nowhere else. `--self-test` checks the arithmetic on fixed vectors and that no proxy, redirect or other address is used (two throwaway servers on 127.0.0.1).
"""
import argparse
import ipaddress
import json
import math
import statistics
import sys
import urllib.error
import urllib.parse
import urllib.request

MIN_COSINE = 0.999
TOP = 5


def loopback(url):
    host = urllib.parse.urlparse(url).hostname or ""
    if host == "localhost":
        return True
    try:
        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return False


class NoRedirect(urllib.request.HTTPRedirectHandler):
    """A redirect is an answer from the address given, not an order to send the texts somewhere else."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise urllib.error.HTTPError(req.full_url, code, "redirects are refused: the texts go only to the address given", headers, fp)


# No proxy (the `http_proxy` variable is not read) and no redirect: a text reaches only the loopback address the owner typed.
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())


def read_texts(path):
    """The entries of the texts file: (texts, queries)."""
    texts, queries, kind, lines = [], [], None, []

    def flush():
        if kind is not None:
            body = "\n".join(lines).strip()
            (texts if kind == "text" else queries).append(body)

    with open(path, encoding="utf-8") as f:
        for line in f.read().split("\n"):
            if line.startswith("### "):
                flush()
                kind, lines = line[4:].strip(), []
                if kind not in ("text", "query"):
                    raise ValueError(f"unknown entry kind {kind!r} in {path}")
            elif kind is not None:
                lines.append(line)
            elif line and not line.startswith("#"):
                raise ValueError(f"text before the first entry in {path}")
    flush()
    return texts, queries


def post(url, body, timeout=600):
    if urllib.parse.urlparse(url).scheme != "http" or not loopback(url):
        raise ValueError(f"{url} is not an http address on this machine: the texts go only to loopback addresses")
    req = urllib.request.Request(url, data=json.dumps(body).encode(), method="POST", headers={"Content-Type": "application/json"})
    with OPENER.open(req, timeout=timeout) as r:
        return json.loads(r.read())


def ollama_embed(base, model, inputs):
    out = []
    for i in range(0, len(inputs), 16):
        out.extend(post(f"{base.rstrip('/')}/api/embed", {"model": model, "input": inputs[i:i + 16]})["embeddings"])
    return out


def llama_embed(base, model, inputs):
    out = []
    root = base.rstrip("/")
    if not root.endswith("/v1"):
        root += "/v1"
    for i in range(0, len(inputs), 16):
        data = post(f"{root}/embeddings", {"model": model, "input": inputs[i:i + 16]})["data"]
        out.extend(d["embedding"] for d in sorted(data, key=lambda d: d["index"]))
    return out


def unit(v):
    n = math.sqrt(sum(x * x for x in v))
    return [x / n for x in v] if n else list(v)


def cosine(a, b):
    return sum(x * y for x, y in zip(unit(a), unit(b)))


def top(query, texts, k=TOP):
    scored = sorted(range(len(texts)), key=lambda i: -cosine(query, texts[i]))
    return scored[:k]


def compare(a_texts, a_queries, b_texts, b_queries):
    """The comparison of two embedding spaces of the same texts: a dict with `passed`."""
    dims = (len(a_texts[0]) if a_texts else 0, len(b_texts[0]) if b_texts else 0)
    r = {"dims": dims, "minCosine": None, "medianCosine": None, "sameTop": 0, "queries": len(a_queries), "differ": []}
    if dims[0] != dims[1] or not dims[0]:
        r["passed"] = False
        r["why"] = f"the dimensions differ: {dims[0]} and {dims[1]}"
        return r
    cos = [cosine(x, y) for x, y in zip(a_texts, b_texts)]
    r["minCosine"], r["medianCosine"] = min(cos), statistics.median(cos)
    for qi, (qa, qb) in enumerate(zip(a_queries, b_queries)):
        ta, tb = top(qa, a_texts), top(qb, b_texts)
        if ta == tb:
            r["sameTop"] += 1
        else:
            r["differ"].append({"query": qi, "ollama": ta, "llama": tb})
    whys = []
    if r["minCosine"] < MIN_COSINE:
        whys.append(f"the lowest cosine is {r['minCosine']:.6f}, under {MIN_COSINE}")
    if r["sameTop"] != r["queries"]:
        whys.append(f"{r['queries'] - r['sameTop']} of {r['queries']} queries have another top {TOP}")
    r["passed"] = not whys
    r["why"] = "; ".join(whys) if whys else "same dimensions, every cosine at least 0.999, the same top 5 in the same order for every query"
    return r


def show(r):
    print(f"dimensions: Ollama {r['dims'][0]}, llama-server {r['dims'][1]}")
    if r["minCosine"] is not None:
        print(f"cosine of the two vectors of each text: lowest {r['minCosine']:.6f}, median {r['medianCosine']:.6f}")
        print(f"queries with the same top {TOP}: {r['sameTop']} of {r['queries']}")
        for d in r["differ"]:
            print(f"  query {d['query'] + 1}: Ollama {d['ollama']}, llama-server {d['llama']}")
    print(("PASS: " if r["passed"] else "FAIL: ") + r["why"])


def guard_test():
    """No proxy, no redirect, no other address: checked against two throwaway servers on this machine (127.0.0.1, any free port)."""
    import http.server
    import os
    import threading

    seen = {"proxy": 0, "target": 0}

    class Quiet(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            seen["proxy"] += 1
            self.send_response(200)
            self.send_header("Content-Length", "0")
            self.end_headers()

        def do_POST(self):
            self.rfile.read(int(self.headers.get("Content-Length", "0")))
            if self.path == "/redirect":
                self.send_response(302)
                self.send_header("Location", f"http://127.0.0.1:{other.server_port}/elsewhere")
                self.end_headers()
                return
            seen["target" if self.server is target else "proxy"] += 1
            body = b'{"ok": true}'
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    target = http.server.HTTPServer(("127.0.0.1", 0), Quiet)
    other = http.server.HTTPServer(("127.0.0.1", 0), Quiet)
    servers = (target, other)
    for srv in servers:
        threading.Thread(target=srv.serve_forever, daemon=True).start()
    saved = {k: os.environ.get(k) for k in ("http_proxy", "HTTP_PROXY")}
    os.environ["http_proxy"] = os.environ["HTTP_PROXY"] = f"http://127.0.0.1:{other.server_port}"
    try:
        assert post(f"http://127.0.0.1:{target.server_port}/ok", {"input": ["x"]}) == {"ok": True}
        assert seen == {"target": 1, "proxy": 0}, f"the proxy variable was used: {seen}"
        try:
            post(f"http://127.0.0.1:{target.server_port}/redirect", {"input": ["x"]})
            raise AssertionError("a redirect was followed")
        except urllib.error.HTTPError as e:
            assert e.code == 302 and "refused" in e.reason, e
        assert seen["proxy"] == 0, f"the texts went to the redirect address: {seen}"
        for bad in ("http://192.168.1.5:11434/api/embed", "https://example.com/x", "ftp://127.0.0.1/x", "file:///etc/passwd"):
            try:
                post(bad, {})
                raise AssertionError(f"{bad} was accepted")
            except ValueError as e:
                assert "loopback" in str(e), e
    finally:
        for srv in servers:
            srv.shutdown()
            srv.server_close()
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v


def self_test():
    """The arithmetic on fixed vectors: equal spaces pass; a small rotation, another dimension and a changed order fail."""
    texts = [[math.cos(i * 0.3), math.sin(i * 0.3), 0.1 * i, 1.0] for i in range(12)]
    queries = [[math.cos(q), math.sin(q), 0.2, 1.0] for q in (0.1, 1.0, 2.0)]
    ok = compare(texts, queries, texts, queries)
    assert ok["passed"] and ok["minCosine"] > 0.999999 and ok["sameTop"] == 3, ok
    scaled = [[x * 3.0 for x in v] for v in texts]
    assert compare(texts, queries, scaled, queries)["passed"], "a scaled vector has the same direction"
    bent = [v[:2] + [v[2] + 0.2, v[3]] for v in texts]
    r = compare(texts, queries, bent, queries)
    assert not r["passed"] and r["minCosine"] < MIN_COSINE, r
    r = compare(texts, queries, [v + [0.0] for v in texts], [q + [0.0] for q in queries])
    assert not r["passed"] and "dimensions differ" in r["why"], r
    swapped = list(texts)
    swapped[0], swapped[11] = texts[11], texts[0]
    r = compare(texts, queries, swapped, queries)
    assert not r["passed"], r
    assert top([1.0, 0.0], [[0.0, 1.0], [1.0, 0.0], [0.7, 0.7]], 2) == [1, 2]
    assert loopback("http://127.0.0.1:11434") and loopback("http://localhost:8080") and loopback("http://[::1]:1")
    assert not loopback("http://192.168.1.5:11434") and not loopback("https://example.com")
    guard_test()
    print("self-test ok")
    return 0


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--ollama", default="http://127.0.0.1:11434")
    ap.add_argument("--model", help="the Ollama model name, for example nomic-embed-text:latest")
    ap.add_argument("--llama", default="http://127.0.0.1:18999", help="the llama-server started with --embedding on the same file")
    ap.add_argument("--texts", default="scripts/embed-compare/texts.txt")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args(argv)
    if a.self_test:
        return self_test()
    if not a.model:
        print("--model is needed (the Ollama name of the embedding model)", file=sys.stderr)
        return 2
    for name, url in (("--ollama", a.ollama), ("--llama", a.llama)):
        if not loopback(url):
            print(f"{name} {url} is not on this machine: the texts go only to loopback addresses", file=sys.stderr)
            return 2
    try:
        texts, queries = read_texts(a.texts)
        if len(texts) < TOP or not queries:
            print(f"{a.texts} needs at least {TOP} texts and one query", file=sys.stderr)
            return 2
        o = ollama_embed(a.ollama, a.model, texts + queries)
        ll = llama_embed(a.llama, a.model, texts + queries)
    except (OSError, ValueError, KeyError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 2
    n = len(texts)
    r = compare(o[:n], o[n:], ll[:n], ll[n:])
    show(r)
    return 0 if r["passed"] else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
