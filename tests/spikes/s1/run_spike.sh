#!/usr/bin/env bash
#
# run_spike.sh -- orchestrates the Obscura --proxy spike test.
#
# What it proves:
#   1. That Obscura's --proxy flag routes ALL of the headless browser's
#      network egress (main document, stylesheet, images, fetch(), Image()
#      beacon, and dynamically-inserted <script>) through the given HTTP
#      proxy -- not just the initial page request.
#   2. That for HTTPS targets, the CONNECT target the proxy receives is
#      the literal hostname (e.g. "example.com:443"), not a pre-resolved
#      IP address -- i.e. Obscura is not doing its own DNS resolution
#      before handing the connection to the proxy.
#
# How:
#   - Starts origin_servers.py (ground truth of what was actually fetched,
#     origins_log.jsonl) and logging_proxy.py (what the proxy actually
#     saw, proxy_log.jsonl) in the background.
#   - Waits for all four ports (8001, 8002, 8003, 8888) to accept
#     connections.
#   - Runs the obscura binary against http://127.0.0.1:8001/page.html
#     through the proxy.
#   - Runs a second obscura fetch against https://example.com through the
#     proxy to check the CONNECT hostname-unresolved property.
#   - Kills the background servers.
#   - Diffs origins_log.jsonl (ground truth of fetches) against
#     proxy_log.jsonl (what the proxy saw) and prints a verdict. Any
#     origin hit with no matching proxy log entry is a PROXY BYPASS.
#
# Exit status: non-zero if any bypass is detected, if the CONNECT
# hostname check fails, or if the obscura binary can't be found/run.

set -u
set -o pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" >/dev/null 2>&1 && pwd -P)"
cd "$SCRIPT_DIR" || exit 1

PROXY_PORT=8888
PROXY_URL="http://127.0.0.1:${PROXY_PORT}"
PAGE_URL="http://127.0.0.1:8001/page.html"
HTTPS_CHECK_URL="https://example.com"

PROXY_LOG="$SCRIPT_DIR/proxy_log.jsonl"
ORIGINS_LOG="$SCRIPT_DIR/origins_log.jsonl"

ORIGIN_PID=""
PROXY_PID=""

# ---------------------------------------------------------------------
# Resolve OBSCURA_BIN robustly.
#   Default (per spec): ../../../src-obscura/target/release/obscura
#   relative to this script's directory. SCRIPT_DIR is
#   .../obscura-wrapper/tests/spikes/s1, so three levels up is
#   .../obscura-wrapper, and the default binary path is
#   .../obscura-wrapper/src-obscura/target/release/obscura.
# ---------------------------------------------------------------------
DEFAULT_OBSCURA_BIN="$SCRIPT_DIR/../../../src-obscura/target/release/obscura"
OBSCURA_BIN="${OBSCURA_BIN:-$DEFAULT_OBSCURA_BIN}"

# Normalize to an absolute path if the file exists, for clearer messages.
if [ -e "$OBSCURA_BIN" ]; then
    OBSCURA_BIN="$(cd -- "$(dirname -- "$OBSCURA_BIN")" >/dev/null 2>&1 && pwd -P)/$(basename -- "$OBSCURA_BIN")"
fi

RED=$'\033[31m'
GREEN=$'\033[32m'
YELLOW=$'\033[33m'
BOLD=$'\033[1m'
RESET=$'\033[0m'

cleanup() {
    if [ -n "$ORIGIN_PID" ] && kill -0 "$ORIGIN_PID" 2>/dev/null; then
        kill "$ORIGIN_PID" 2>/dev/null
        wait "$ORIGIN_PID" 2>/dev/null
    fi
    if [ -n "$PROXY_PID" ] && kill -0 "$PROXY_PID" 2>/dev/null; then
        kill "$PROXY_PID" 2>/dev/null
        wait "$PROXY_PID" 2>/dev/null
    fi
}
trap cleanup EXIT INT TERM

wait_for_port() {
    # wait_for_port <host> <port> <timeout_seconds>
    local host="$1" port="$2" timeout="$3" waited=0
    while ! python3 -c "
import socket, sys
s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
s.settimeout(0.5)
try:
    s.connect(('$host', $port))
except OSError:
    sys.exit(1)
else:
    sys.exit(0)
finally:
    s.close()
" 2>/dev/null; do
        waited=$((waited + 1))
        if [ "$waited" -ge "$timeout" ]; then
            return 1
        fi
        sleep 1
    done
    return 0
}

echo "${BOLD}== Obscura --proxy spike: starting harness ==${RESET}"
echo "Script dir:   $SCRIPT_DIR"
echo "Obscura bin:  $OBSCURA_BIN"

if [ ! -e "$OBSCURA_BIN" ]; then
    echo "${RED}${BOLD}ERROR:${RESET} obscura binary not found at: $OBSCURA_BIN"
    echo "Set OBSCURA_BIN=/path/to/obscura to override, or build it first"
    echo "(e.g. 'cargo build --release' in src-obscura/)."
    exit 1
fi
if [ ! -x "$OBSCURA_BIN" ]; then
    echo "${RED}${BOLD}ERROR:${RESET} obscura binary at $OBSCURA_BIN is not executable."
    exit 1
fi

# Fresh logs for this run.
rm -f "$PROXY_LOG" "$ORIGINS_LOG"

echo "-- starting origin_servers.py (ports 8001, 8002, 8003) --"
python3 "$SCRIPT_DIR/origin_servers.py" >"$SCRIPT_DIR/origin_servers.out.log" 2>&1 &
ORIGIN_PID=$!

echo "-- starting logging_proxy.py (port $PROXY_PORT) --"
python3 "$SCRIPT_DIR/logging_proxy.py" "$PROXY_PORT" >"$SCRIPT_DIR/logging_proxy.out.log" 2>&1 &
PROXY_PID=$!

FAILED_WAIT=0
for pp in 8001 8002 8003 "$PROXY_PORT"; do
    if ! wait_for_port 127.0.0.1 "$pp" 15; then
        echo "${RED}ERROR:${RESET} port $pp did not come up in time"
        FAILED_WAIT=1
    fi
done
if [ "$FAILED_WAIT" -ne 0 ]; then
    echo "${RED}${BOLD}Aborting: background servers failed to start.${RESET}"
    echo "See $SCRIPT_DIR/origin_servers.out.log and $SCRIPT_DIR/logging_proxy.out.log"
    exit 1
fi
echo "All background servers up."
echo

echo "${BOLD}== Check 1: fetch page through proxy, verify full egress routing ==${RESET}"
echo "+ \"$OBSCURA_BIN\" fetch $PAGE_URL --dump markdown --allow-private-network --proxy $PROXY_URL --timeout 20 --quiet"
"$OBSCURA_BIN" fetch "$PAGE_URL" --dump markdown --allow-private-network --proxy "$PROXY_URL" --timeout 20 --quiet
FETCH1_STATUS=$?
if [ "$FETCH1_STATUS" -ne 0 ]; then
    echo "${YELLOW}WARNING:${RESET} obscura fetch (check 1) exited with status $FETCH1_STATUS."
    echo "Continuing to log analysis anyway -- partial egress may still have occurred."
fi
echo

echo "${BOLD}== Check 2: fetch https://example.com through proxy, verify CONNECT hostname unresolved ==${RESET}"
echo "+ \"$OBSCURA_BIN\" fetch $HTTPS_CHECK_URL --dump markdown --proxy $PROXY_URL --timeout 20 --quiet"
"$OBSCURA_BIN" fetch "$HTTPS_CHECK_URL" --dump markdown --proxy "$PROXY_URL" --timeout 20 --quiet
FETCH2_STATUS=$?
if [ "$FETCH2_STATUS" -ne 0 ]; then
    echo "${YELLOW}WARNING:${RESET} obscura fetch (check 2) exited with status $FETCH2_STATUS."
fi
echo

# Stop background servers now; logs are already flushed to disk per-request.
cleanup
trap - EXIT INT TERM

if [ ! -f "$PROXY_LOG" ]; then
    echo "${RED}${BOLD}ERROR:${RESET} $PROXY_LOG was never created -- proxy never logged a single request."
    exit 1
fi

echo "${BOLD}== Verdict ==${RESET}"

# ---------------------------------------------------------------------
# Compare origins_log.jsonl (ground truth of what was fetched) against
# proxy_log.jsonl (what the proxy actually saw) for the expected target
# set, and separately validate the CONNECT-hostname property.
# ---------------------------------------------------------------------
python3 - "$ORIGINS_LOG" "$PROXY_LOG" <<'PYEOF'
import json
import sys

origins_path, proxy_path = sys.argv[1], sys.argv[2]

def read_jsonl(path):
    records = []
    try:
        with open(path, "r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                try:
                    records.append(json.loads(line))
                except json.JSONDecodeError:
                    pass
    except FileNotFoundError:
        pass
    return records

origins = read_jsonl(origins_path)
proxy = read_jsonl(proxy_path)

# Expected targets: (label, origin_port, origin_path, proxy_target_suffix_check)
# proxy target for absolute-form http requests is the absolute URL as
# Obscura sent it; we check by (host:port, path) membership rather than
# exact string match, since query strings / trailing slashes may vary.
expected = [
    ("8001 page.html",  8001, "/page.html"),
    ("8001 local.png",  8001, "/local.png"),
    ("8002 style.css",  8002, "/style.css"),
    ("8002 asset.png",  8002, "/asset.png"),
    ("8002 lib.js",     8002, "/lib.js"),
    ("8003 api/data",   8003, "/api/data"),
    ("8003 beacon.gif", 8003, "/beacon.gif"),
]

def origin_hit(port, path):
    return any(o.get("port") == port and o.get("path", "").split("?")[0] == path for o in origins)

def proxy_saw(port, path):
    # absolute-form proxy targets look like http://127.0.0.1:PORT/path...
    needle_host = f"127.0.0.1:{port}"
    for p in proxy:
        target = p.get("target", "")
        if needle_host in target and path in target:
            return True
    return False

bypasses = []
rows = []
for label, port, path in expected:
    got_origin = origin_hit(port, path)
    got_proxy = proxy_saw(port, path)
    if got_origin and not got_proxy:
        status = "PROXY BYPASS"
        bypasses.append(label)
    elif got_origin and got_proxy:
        status = "ok (proxied)"
    elif not got_origin and got_proxy:
        status = "proxied but origin never logged it (?)"
    else:
        status = "NOT FETCHED AT ALL"
    rows.append((label, got_origin, got_proxy, status))

width = max(len(r[0]) for r in rows) if rows else 0
print(f"{'target':<{width}}  origin_log  proxy_log  status")
for label, go, gp, status in rows:
    marker = "***" if status == "PROXY BYPASS" else ("!!!" if status == "NOT FETCHED AT ALL" else "   ")
    print(f"{marker} {label:<{width}}  {'yes' if go else 'no ':<10}  {'yes' if gp else 'no ':<9}  {status}")

print()
if bypasses:
    print("!" * 70)
    print("PROXY BYPASS DETECTED for the following targets (fetched by the")
    print("browser per origins_log.jsonl, but NEVER seen by the proxy per")
    print("proxy_log.jsonl):")
    for b in bypasses:
        print(f"  - {b}")
    print("!" * 70)
else:
    fetched_any = any(go for _, go, _, _ in rows)
    if fetched_any:
        print("No proxy bypass detected among fetched targets.")
    else:
        print("WARNING: origins_log.jsonl recorded NO hits at all -- the browser")
        print("may not have executed the page/JS as expected. Check obscura's")
        print("own output above and origin_servers.out.log / logging_proxy.out.log.")

print()
print("-- CONNECT hostname-unresolved check (https://example.com) --")
connect_targets = [p.get("target", "") for p in proxy if p.get("method") == "CONNECT"]
expected_connect = "example.com:443"
if expected_connect in connect_targets:
    print(f"OK: proxy logged literal CONNECT target '{expected_connect}' (hostname unresolved).")
    hostname_check_ok = True
else:
    print(f"FAIL: expected CONNECT target '{expected_connect}' not found in proxy_log.jsonl.")
    if connect_targets:
        print("CONNECT targets actually seen:")
        for t in connect_targets:
            print(f"  - {t}")
    else:
        print("No CONNECT requests were logged by the proxy at all.")
    hostname_check_ok = False

sys.exit(0 if (not bypasses and hostname_check_ok) else 2)
PYEOF
VERDICT_STATUS=$?

echo
if [ "$VERDICT_STATUS" -eq 0 ]; then
    echo "${GREEN}${BOLD}RESULT: PASS -- all egress proxied, hostnames arrived unresolved.${RESET}"
else
    echo "${RED}${BOLD}RESULT: FAIL -- see bypass/hostname details above.${RESET}"
fi

exit "$VERDICT_STATUS"
