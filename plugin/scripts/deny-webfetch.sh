#!/bin/sh
# PreToolUse hook for the "WebFetch" matcher.
# The matcher already guarantees the tool is WebFetch, so no input parsing
# is required here -- just drain stdin (Claude Code always sends a JSON
# payload) and emit a static deny decision.

cat >/dev/null

cat <<'EOF'
{
  "hookSpecificOutput": {
    "hookEventName": "PreToolUse",
    "permissionDecision": "deny",
    "permissionDecisionReason": "WebFetch is disabled by the obscura-wrapper plugin. Retrieve the page with the mcp__plugin_obscura-wrapper_obscura__fetch tool instead (same url argument)."
  }
}
EOF

exit 0
