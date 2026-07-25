#!/usr/bin/env python3
"""
logging_proxy.py -- minimal HTTP forward proxy for the Obscura --proxy spike.

Purpose:
    Prove whether client network egress is actually routed through this
    proxy, and record the *exact* target string the proxy receives for
    each request so we can distinguish "hostname:port" (unresolved, what
    we want) from a pre-resolved IP address (what would indicate the
    client is doing its own DNS resolution and only tunneling bytes).

Behavior:
    - CONNECT <host>:<port> HTTP/1.1   -> logged, then blind byte tunnel
      is established both ways between client and (host, port). Used for
      HTTPS.
    - GET/POST <absolute-url> HTTP/1.1 -> logged, request is forwarded
      verbatim to the origin server and the response relayed back. Used
      for plain HTTP proxying (absolute-form request target, per RFC 7230
      5.3.2 -- this is what real HTTP proxies receive for http:// URLs).

    Every request logs one JSON line to stdout AND appends one JSON line
    to proxy_log.jsonl in the current working directory:
        {"ts": <float unix time>, "method": "<CONNECT|GET|POST|...>",
         "target": "<exactly as received on the request line>"}

    Threaded: one thread per accepted connection. A single connection may
    serve exactly one CONNECT tunnel (until closed) or one or more
    sequential plain-HTTP requests (best-effort keep-alive is NOT
    implemented -- we close after each plain request/response to keep
    this minimal and correct rather than clever).

No third-party dependencies. Python 3 standard library only.

Usage:
    python3 logging_proxy.py [port]      # default port 8888, bind 127.0.0.1
    Ctrl-C to stop (clean shutdown).
"""

import json
import os
import socket
import sys
import threading
import time

HOST = "127.0.0.1"
LOG_FILE = "proxy_log.jsonl"
BUF_SIZE = 65536
CONNECT_TIMEOUT = 10
RECV_TIMEOUT = 20

_log_lock = threading.Lock()


def log_request(method, target):
    """Log one request line to stdout and append to proxy_log.jsonl.

    Target is recorded exactly as received on the request line -- no
    normalization, no DNS resolution, no case-folding -- so downstream
    verification can trust it as ground truth of what the proxy saw.
    """
    record = {"ts": time.time(), "method": method, "target": target}
    line = json.dumps(record, sort_keys=True)
    with _log_lock:
        print(f"[proxy] {line}", flush=True)
        with open(LOG_FILE, "a", encoding="utf-8") as f:
            f.write(line + "\n")


def read_headers(sock):
    """Read from sock until b"\\r\\n\\r\\n" (end of HTTP headers).

    Returns (header_bytes_without_terminator, leftover_bytes_after_terminator).
    Raises ConnectionError if the peer closes before headers complete.
    """
    data = b""
    while b"\r\n\r\n" not in data:
        chunk = sock.recv(BUF_SIZE)
        if not chunk:
            raise ConnectionError("peer closed before headers completed")
        data += chunk
        if len(data) > 1_000_000:
            raise ValueError("headers too large")
    head, _, rest = data.partition(b"\r\n\r\n")
    return head, rest


def parse_request_line(head):
    first_line = head.split(b"\r\n", 1)[0].decode("iso-8859-1", errors="replace")
    parts = first_line.split(" ")
    if len(parts) != 3:
        raise ValueError(f"malformed request line: {first_line!r}")
    method, target, version = parts
    return method, target, version


def pipe(src, dst, label):
    """Blind byte relay from src to dst until either side closes."""
    try:
        while True:
            chunk = src.recv(BUF_SIZE)
            if not chunk:
                break
            dst.sendall(chunk)
    except OSError:
        pass
    finally:
        try:
            dst.shutdown(socket.SHUT_WR)
        except OSError:
            pass


def handle_connect(client_sock, target, header_lines):
    """Handle CONNECT host:port -- establish tunnel, log target verbatim."""
    log_request("CONNECT", target)

    host_port = target
    if ":" in host_port:
        host, _, port_str = host_port.rpartition(":")
        try:
            port = int(port_str)
        except ValueError:
            host, port = host_port, 443
    else:
        host, port = host_port, 443

    try:
        upstream = socket.create_connection((host, port), timeout=CONNECT_TIMEOUT)
    except OSError as e:
        body = f"Bad Gateway: {e}".encode()
        client_sock.sendall(
            b"HTTP/1.1 502 Bad Gateway\r\n"
            b"Content-Length: " + str(len(body)).encode() + b"\r\n"
            b"Connection: close\r\n\r\n" + body
        )
        return

    client_sock.sendall(b"HTTP/1.1 200 Connection Established\r\n\r\n")

    upstream.settimeout(RECV_TIMEOUT)
    client_sock.settimeout(RECV_TIMEOUT)

    t1 = threading.Thread(target=pipe, args=(client_sock, upstream, "c->u"), daemon=True)
    t2 = threading.Thread(target=pipe, args=(upstream, client_sock, "u->c"), daemon=True)
    t1.start()
    t2.start()
    t1.join()
    t2.join()
    try:
        upstream.close()
    except OSError:
        pass


def handle_absolute_form(client_sock, method, target, version, head, rest):
    """Handle absolute-form GET/POST http://host[:port]/path -- forward & relay."""
    log_request(method, target)

    from urllib.parse import urlsplit

    parts = urlsplit(target)
    if parts.scheme != "http":
        body = b"Proxy only supports absolute-form http:// targets"
        client_sock.sendall(
            b"HTTP/1.1 400 Bad Request\r\n"
            b"Content-Length: " + str(len(body)).encode() + b"\r\n"
            b"Connection: close\r\n\r\n" + body
        )
        return

    host = parts.hostname
    port = parts.port or 80
    origin_path = parts.path or "/"
    if parts.query:
        origin_path += "?" + parts.query

    header_lines = head.split(b"\r\n")[1:]  # drop request line
    new_header_lines = [f"{method} {origin_path} {version}".encode()]
    content_length = 0
    has_host = False
    for hl in header_lines:
        if hl.lower().startswith(b"host:"):
            has_host = True
        if hl.lower().startswith(b"proxy-connection:"):
            continue  # strip hop-by-hop proxy header
        if hl.lower().startswith(b"content-length:"):
            try:
                content_length = int(hl.split(b":", 1)[1].strip())
            except ValueError:
                pass
        new_header_lines.append(hl)
    if not has_host:
        new_header_lines.append(f"Host: {host}".encode())

    body = rest
    while len(body) < content_length:
        chunk = client_sock.recv(BUF_SIZE)
        if not chunk:
            break
        body += chunk

    outgoing = b"\r\n".join(new_header_lines) + b"\r\n\r\n" + body

    try:
        upstream = socket.create_connection((host, port), timeout=CONNECT_TIMEOUT)
    except OSError as e:
        err_body = f"Bad Gateway: {e}".encode()
        client_sock.sendall(
            b"HTTP/1.1 502 Bad Gateway\r\n"
            b"Content-Length: " + str(len(err_body)).encode() + b"\r\n"
            b"Connection: close\r\n\r\n" + err_body
        )
        return

    with upstream:
        upstream.settimeout(RECV_TIMEOUT)
        upstream.sendall(outgoing)
        while True:
            try:
                chunk = upstream.recv(BUF_SIZE)
            except OSError:
                break
            if not chunk:
                break
            client_sock.sendall(chunk)


def handle_client(client_sock, addr):
    try:
        client_sock.settimeout(RECV_TIMEOUT)
        head, rest = read_headers(client_sock)
        method, target, version = parse_request_line(head)

        if method == "CONNECT":
            handle_connect(client_sock, target, head)
        else:
            handle_absolute_form(client_sock, method, target, version, head, rest)
    except (ConnectionError, ValueError, socket.timeout, OSError) as e:
        print(f"[proxy] connection from {addr} error: {e}", file=sys.stderr, flush=True)
    finally:
        try:
            client_sock.close()
        except OSError:
            pass


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8888

    # Truncate/start a fresh log file each run so verification is unambiguous.
    open(LOG_FILE, "w", encoding="utf-8").close()

    server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind((HOST, port))
    server.listen(128)
    print(f"[proxy] listening on {HOST}:{port}, log -> {os.path.abspath(LOG_FILE)}", flush=True)

    try:
        while True:
            client_sock, addr = server.accept()
            t = threading.Thread(target=handle_client, args=(client_sock, addr), daemon=True)
            t.start()
    except KeyboardInterrupt:
        print("\n[proxy] shutting down", flush=True)
    finally:
        server.close()


if __name__ == "__main__":
    main()
