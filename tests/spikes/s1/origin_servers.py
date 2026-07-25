#!/usr/bin/env python3
"""
origin_servers.py -- three tiny HTTP origin servers for the Obscura --proxy spike.

Purpose:
    Provide ground truth of what actually got fetched. Each server logs
    every request it receives (regardless of whether it arrived via the
    proxy or not) to origins_log.jsonl in the current working directory,
    tagged with the port it was received on. Comparing this log against
    logging_proxy.py's proxy_log.jsonl tells us whether every fetch the
    browser made was routed through the proxy (no bypass) or not.

Servers (all on 127.0.0.1):
    :8001 -- "page origin". Serves /page.html, which references:
        (a) same-origin  <img src="/local.png">
        (b) cross-origin <link href="http://127.0.0.1:8002/style.css">
        (c) cross-origin <img src="http://127.0.0.1:8002/asset.png">
        (d) inline <script> that fetch()'es http://127.0.0.1:8003/api/data
            and creates an Image() beacon to http://127.0.0.1:8003/beacon.gif
        (e) JS-inserted <script src="http://127.0.0.1:8002/lib.js">
        Also serves /local.png (same-origin image referenced by (a)).
    :8002 -- "simulated CDN". Serves /style.css, /asset.png, /lib.js.
    :8003 -- "third-party API". Serves /api/data (JSON) and /beacon.gif.

Every server in one process via threading.Thread + one HTTPServer each.
Ctrl-C for clean shutdown of all three.

No third-party dependencies. Python 3 standard library only.

Usage:
    python3 origin_servers.py
"""

import json
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

HOST = "127.0.0.1"
LOG_FILE = "origins_log.jsonl"

_log_lock = threading.Lock()

# A valid, minimal 1x1 transparent PNG (67 bytes), hardcoded.
PNG_1X1 = bytes.fromhex(
    "89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489"
    "0000000a49444154789c6360000002000100ffff03000006000557bfabd4000000"
    "0049454e44ae426082"
)

# A valid, minimal 1x1 transparent GIF (43 bytes), hardcoded -- used as beacon.
GIF_1X1 = bytes.fromhex(
    "47494638396101000100800000000000ffffff21f9040100000000"
    "2c00000000010001000002024401003b"
)

PAGE_HTML = """<!doctype html>
<html>
<head>
<title>Obscura proxy spike page</title>
<link rel="stylesheet" href="http://127.0.0.1:8002/style.css">
</head>
<body>
<h1>Obscura proxy spike</h1>
<img src="/local.png" alt="same-origin image">
<img src="http://127.0.0.1:8002/asset.png" alt="cross-origin CDN image">
<script>
fetch("http://127.0.0.1:8003/api/data")
  .then(function (r) { return r.json(); })
  .then(function (data) { console.log("api/data ->", data); })
  .catch(function (err) { console.error("api/data fetch failed", err); });

var beacon = new Image();
beacon.src = "http://127.0.0.1:8003/beacon.gif";

var s = document.createElement("script");
s.src = "http://127.0.0.1:8002/lib.js";
document.head.appendChild(s);
</script>
</body>
</html>
"""

STYLE_CSS = "body { font-family: sans-serif; background: #fff; }\n"
LIB_JS = "console.log('lib.js loaded from simulated CDN');\n"
API_JSON = json.dumps({"ok": True, "source": "8003/api/data"}).encode("utf-8")


def log_hit(port, method, path):
    record = {"ts": time.time(), "port": port, "method": method, "path": path}
    line = json.dumps(record, sort_keys=True)
    with _log_lock:
        print(f"[origin:{port}] {line}", flush=True)
        with open(LOG_FILE, "a", encoding="utf-8") as f:
            f.write(line + "\n")


def make_handler(port, routes):
    """routes: dict path -> (content_type, bytes)"""

    class Handler(BaseHTTPRequestHandler):
        server_version = f"SpikeOrigin/{port}"

        def log_message(self, fmt, *args):
            pass  # silence default stderr access logging; we log via JSONL

        def _serve(self, method):
            log_hit(port, method, self.path)
            entry = routes.get(self.path)
            if entry is None:
                body = b"not found"
                self.send_response(404)
                self.send_header("Content-Type", "text/plain")
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Access-Control-Allow-Origin", "*")
                self.end_headers()
                if method == "GET":
                    self.wfile.write(body)
                return
            content_type, body = entry
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Access-Control-Allow-Origin", "*")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            if method == "GET":
                self.wfile.write(body)

        def do_GET(self):
            self._serve("GET")

        def do_HEAD(self):
            self._serve("HEAD")

        def do_OPTIONS(self):
            log_hit(port, "OPTIONS", self.path)
            self.send_response(204)
            self.send_header("Access-Control-Allow-Origin", "*")
            self.send_header("Access-Control-Allow-Methods", "GET, OPTIONS")
            self.end_headers()

    return Handler


def build_8001_routes():
    return {
        "/page.html": ("text/html; charset=utf-8", PAGE_HTML.encode("utf-8")),
        "/local.png": ("image/png", PNG_1X1),
    }


def build_8002_routes():
    return {
        "/style.css": ("text/css; charset=utf-8", STYLE_CSS.encode("utf-8")),
        "/asset.png": ("image/png", PNG_1X1),
        "/lib.js": ("application/javascript; charset=utf-8", LIB_JS.encode("utf-8")),
    }


def build_8003_routes():
    return {
        "/api/data": ("application/json", API_JSON),
        "/beacon.gif": ("image/gif", GIF_1X1),
    }


def serve_forever(server):
    try:
        server.serve_forever(poll_interval=0.2)
    except OSError:
        pass


def main():
    # Fresh log each run so verification is unambiguous.
    open(LOG_FILE, "w", encoding="utf-8").close()

    servers = []
    configs = [
        (8001, build_8001_routes()),
        (8002, build_8002_routes()),
        (8003, build_8003_routes()),
    ]
    for port, routes in configs:
        handler_cls = make_handler(port, routes)
        httpd = HTTPServer((HOST, port), handler_cls)
        servers.append(httpd)
        print(f"[origin:{port}] listening on {HOST}:{port}, routes={sorted(routes)}", flush=True)

    threads = [threading.Thread(target=serve_forever, args=(s,), daemon=True) for s in servers]
    for t in threads:
        t.start()

    try:
        while True:
            time.sleep(1)
    except KeyboardInterrupt:
        print("\n[origin] shutting down", flush=True)
    finally:
        for s in servers:
            s.shutdown()
            s.server_close()


if __name__ == "__main__":
    main()
