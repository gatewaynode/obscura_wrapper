#!/usr/bin/env python3
"""
SPIKE STUB -- replaced by the Rust obscura-wrapper binary in M3.
No guardrails here beyond obscura defaults; do not ship.

Minimal MCP (Model Context Protocol) server, stdio transport, JSON-RPC 2.0,
newline-delimited JSON on stdin/stdout. Python 3 standard library only.

Exposes a single tool, "fetch", which shells out to the real headless-browser
binary (path given via the OBSCURA_BIN environment variable) and returns the
page as markdown.
"""

import json
import os
import subprocess
import sys
from urllib.parse import urlparse

PROTOCOL_VERSION_DEFAULT = "2025-06-18"
SERVER_NAME = "obscura"
SERVER_VERSION = "0.0.1-spike"

FETCH_TOOL = {
    "name": "fetch",
    "description": "Fetch a web page and return it as markdown via the Obscura headless browser.",
    "inputSchema": {
        "type": "object",
        "properties": {
            "url": {
                "type": "string",
                "description": "http(s) URL to fetch",
            }
        },
        "required": ["url"],
    },
}


def log(msg):
    """Diagnostics go to stderr only -- stdout is reserved for JSON-RPC."""
    print(f"[obscura-mcp-stub] {msg}", file=sys.stderr, flush=True)


def write_message(obj):
    sys.stdout.write(json.dumps(obj))
    sys.stdout.write("\n")
    sys.stdout.flush()


def make_result(msg_id, result):
    return {"jsonrpc": "2.0", "id": msg_id, "result": result}


def make_error(msg_id, code, message):
    return {"jsonrpc": "2.0", "id": msg_id, "error": {"code": code, "message": message}}


def handle_initialize(msg_id, params):
    params = params or {}
    client_protocol_version = params.get("protocolVersion") or PROTOCOL_VERSION_DEFAULT
    result = {
        "protocolVersion": client_protocol_version,
        "capabilities": {"tools": {}},
        "serverInfo": {"name": SERVER_NAME, "version": SERVER_VERSION},
    }
    write_message(make_result(msg_id, result))


def handle_tools_list(msg_id, params):
    write_message(make_result(msg_id, {"tools": [FETCH_TOOL]}))


def _error_tool_result(text):
    return {"content": [{"type": "text", "text": text}], "isError": True}


def handle_tools_call(msg_id, params):
    params = params or {}
    name = params.get("name")
    arguments = params.get("arguments") or {}

    if name != "fetch":
        write_message(
            make_result(msg_id, _error_tool_result(f"unknown tool: {name!r}"))
        )
        return

    url = arguments.get("url", "")
    parsed = urlparse(url)
    if parsed.scheme not in ("http", "https") or not parsed.netloc:
        write_message(
            make_result(
                msg_id,
                _error_tool_result(
                    f"rejected: url must be http(s), got {url!r}"
                ),
            )
        )
        return

    obscura_bin = os.environ.get("OBSCURA_BIN")
    if not obscura_bin:
        write_message(
            make_result(msg_id, _error_tool_result("fetch failed: OBSCURA_BIN is not set"))
        )
        return

    cmd = [obscura_bin, "fetch", url, "--dump", "markdown", "--timeout", "30", "--quiet"]
    try:
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            timeout=45,
        )
    except subprocess.TimeoutExpired:
        log(f"fetch timed out after 45s wall clock: {url}")
        write_message(
            make_result(msg_id, _error_tool_result("fetch failed: timed out after 45s"))
        )
        return
    except OSError as exc:
        log(f"failed to spawn obscura binary ({obscura_bin!r}): {exc}")
        write_message(
            make_result(msg_id, _error_tool_result(f"fetch failed: could not run obscura binary: {exc}"))
        )
        return

    if proc.returncode != 0:
        stderr_snippet = (proc.stderr or "").strip()[:500]
        log(f"obscura exited {proc.returncode} for {url}: {stderr_snippet}")
        write_message(
            make_result(
                msg_id,
                _error_tool_result(f"fetch failed: {stderr_snippet}"),
            )
        )
        return

    write_message(make_result(msg_id, {"content": [{"type": "text", "text": proc.stdout}]}))


METHOD_HANDLERS = {
    "initialize": handle_initialize,
    "tools/list": handle_tools_list,
    "tools/call": handle_tools_call,
}


def dispatch(msg):
    method = msg.get("method")
    msg_id = msg.get("id")
    is_notification = "id" not in msg

    if method == "notifications/initialized":
        # Notification: no response.
        log("client sent notifications/initialized")
        return

    handler = METHOD_HANDLERS.get(method)
    if handler is None:
        if is_notification:
            log(f"ignoring unknown notification: {method!r}")
            return
        write_message(make_error(msg_id, -32601, f"Method not found: {method!r}"))
        return

    if is_notification:
        # Unexpected: none of our known methods are notifications. Ignore.
        log(f"ignoring notification for request-style method: {method!r}")
        return

    handler(msg_id, msg.get("params"))


def main():
    log(f"starting, OBSCURA_BIN={os.environ.get('OBSCURA_BIN')!r}")
    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError as exc:
            log(f"skipping malformed line ({exc}): {line[:200]!r}")
            continue

        try:
            dispatch(msg)
        except Exception as exc:  # noqa: BLE001 - keep the server alive
            log(f"unhandled error dispatching {msg.get('method')!r}: {exc}")
            msg_id = msg.get("id")
            if msg_id is not None:
                write_message(make_error(msg_id, -32603, f"Internal error: {exc}"))

    log("stdin closed (EOF), exiting")


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
