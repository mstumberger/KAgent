"""A fake MikroTik REST router over TLS on loopback (from documentation, not recorded): a self-signed certificate made for the walk,
fixtures for what the network view reads, and an address list that can be written."""
import json, ssl, subprocess, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

FIXTURES = {
    "/system/resource": {"version": "7.16 (stable)", "uptime": "1d2h", "board-name": "walk-router", "cpu-load": "3", "free-memory": "100000000", "total-memory": "200000000"},
    "/system/identity": {"name": "walk-router"},
    "/ip/address": [{".id": "*1", "address": "192.168.88.1/24", "interface": "bridge"}, {".id": "*2", "address": "198.51.100.20/24", "interface": "ether1"}],
    "/ip/route": [{".id": "*3", "dst-address": "0.0.0.0/0", "gateway": "198.51.100.1", "immediate-gw": "198.51.100.1%ether1"}],
    "/ip/dns": {"servers": "203.0.113.53", "allow-remote-requests": "true"},
    "/ip/dns/cache": [], "/ip/firewall/raw": [], "/ip/firewall/filter": [], "/ipv6/firewall/filter": [], "/ipv6/firewall/address-list": [],
    "/ip/arp": [{".id": "*5", "address": "192.168.88.20", "mac-address": "AA:BB:CC:00:00:20", "interface": "bridge"}],
    "/ip/dhcp-server/lease": [{".id": "*6", "address": "192.168.88.20", "mac-address": "AA:BB:CC:00:00:20", "host-name": "walk-laptop", "status": "bound"}],
    "/log": [], "/interface": [{".id": "*7", "name": "ether1", "type": "ether", "running": "true", "rx-byte": "1000", "tx-byte": "2000"}],
}


class FakeRouter:
    def __init__(self, port, folder):
        self.port, self.entries, self.writes, self.requests = port, [], [], []
        cert, key = f"{folder}/router.crt", f"{folder}/router.key"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-keyout", key, "-out", cert,
                        "-days", "2", "-nodes", "-subj", "/CN=walk-router", "-addext", "subjectAltName=IP:127.0.0.1"], check=True, capture_output=True)
        self.server = ThreadingHTTPServer(("127.0.0.1", port), _handler(self))
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(cert, key)
        self.server.socket = ctx.wrap_socket(self.server.socket, server_side=True)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


def _handler(fake):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *a):
            pass

        def reply(self, status, value):
            data = json.dumps(value).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def path_(self):
            return self.path.split("?")[0].removeprefix("/rest")

        def do_GET(self):
            path = self.path_()
            fake.requests.append(("GET", path))
            if path == "/ip/firewall/address-list":
                return self.reply(200, fake.entries)
            if path in FIXTURES:
                return self.reply(200, FIXTURES[path])
            self.reply(404, {"error": 404, "message": "Not Found"})

        def do_PUT(self):
            body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
            fake.writes.append(("PUT", self.path_(), body))
            if self.path_() != "/ip/firewall/address-list":
                return self.reply(400, {"error": 400, "message": "Bad Request"})
            entry = {".id": f"*{100 + len(fake.entries)}", "dynamic": "true", "creation-time": "2026-12-27 02:00:00", **body}
            fake.entries.append(entry)
            self.reply(201, entry)

        def do_DELETE(self):
            wanted = self.path_().rsplit("/", 1)[-1].replace("%2A", "*")
            fake.writes.append(("DELETE", self.path_(), None))
            fake.entries[:] = [e for e in fake.entries if e[".id"] != wanted]
            self.reply(204, {})

    return Handler
