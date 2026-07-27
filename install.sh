#!/usr/bin/env bash
#
# install.sh — installer for the obscura-wrapper Claude Code plugin.
#
# What this does, in order:
#   1. Resolves scope (user/global, project, or local) from a flag, or by
#      prompting interactively, or fails closed if neither is possible.
#   2. Preflights required tools: cargo, cargo-make, claude CLI.
#   3. Builds the plugin binaries via `cargo make package` (run from the
#      repo root) and asserts plugin/bin/obscura-wrapper and
#      plugin/bin/obscura exist and are non-empty.
#   4. Registers the `gatewaynode` marketplace with the Claude Code CLI
#      (idempotent — skipped if already registered).
#   5. Installs `obscura-wrapper@gatewaynode` via the Claude Code CLI
#      (idempotent — skipped if already installed).
#   6. Verifies via `claude plugin list` that the plugin is present and
#      prints a success message.
#
# Design note: this script never edits settings.json (global, project, or
# local) directly. All plugin/marketplace state is owned and mutated
# exclusively via the `claude plugin ...` subcommands, which is the
# supported, non-interactive interface the Claude Code CLI provides for
# this purpose. If a future CLI version stops supporting one of these
# subcommands, fix it there — do not "helpfully" hand-edit settings.json
# as a workaround.
#
# Usage:
#   ./install.sh --global              # install for all sessions (user scope)
#   ./install.sh --project             # install for this repo only (project scope)
#   ./install.sh --scope <user|project|local>
#   ./install.sh -h | --help
#
# Safe to re-run: every step is idempotent.

set -euo pipefail

PREFIX="[install]"

log() {
  printf '%s %s\n' "$PREFIX" "$*"
}

die() {
  printf '%s ERROR: %s\n' "$PREFIX" "$*" >&2
  exit 1
}

have() {
  command -v "$1" >/dev/null 2>&1
}

usage() {
  cat <<'EOF'
Usage: install.sh [--global | --project | --scope <user|project|local>] [-h|--help]

Installs the obscura-wrapper Claude Code plugin (marketplace: gatewaynode).

Options:
  --global            Install for all sessions (Claude Code CLI scope: user)
  --project           Install for this repo only (Claude Code CLI scope: project)
  --scope <SCOPE>     Explicit scope: user, project, or local
  -h, --help          Show this help and exit

If no scope flag is given and this is an interactive terminal, you will be
prompted to choose. In non-interactive contexts (CI, pipes) a scope flag
is required — the script refuses to guess.

This script does not edit settings.json. It builds the plugin binaries via
`cargo make package` and drives installation entirely through the
`claude plugin ...` CLI subcommands.
EOF
}

# ---------------------------------------------------------------------------
# Argument parsing
# ---------------------------------------------------------------------------

SCOPE=""

while [ $# -gt 0 ]; do
  case "$1" in
    --global)
      SCOPE="user"
      shift
      ;;
    --project)
      SCOPE="project"
      shift
      ;;
    --scope)
      [ $# -ge 2 ] || die "--scope requires an argument (user|project|local)"
      SCOPE="$2"
      shift 2
      ;;
    --scope=*)
      SCOPE="${1#--scope=}"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "Unknown argument: $1 (see --help)"
      ;;
  esac
done

# ---------------------------------------------------------------------------
# Functions
# ---------------------------------------------------------------------------

pick_scope() {
  if [ -n "$SCOPE" ]; then
    case "$SCOPE" in
      user|project|local) ;;
      *) die "Invalid --scope value '$SCOPE' (expected user|project|local)" ;;
    esac
    log "Scope: $SCOPE (from flag)"
    return
  fi

  if [ -t 0 ]; then
    log "No scope flag given."
    printf '%s Install for (g)lobal/all sessions or (p)roject/this repo only? [g/p]: ' "$PREFIX"
    read -r answer
    case "$answer" in
      g|G|global) SCOPE="user" ;;
      p|P|project) SCOPE="project" ;;
      *) die "Unrecognized answer '$answer'. Rerun with --global or --project." ;;
    esac
    log "Scope: $SCOPE (from prompt)"
  else
    die "No scope specified and input is not a terminal. Pass --global or --project (or --scope <user|project|local>)."
  fi
}

preflight() {
  log "Running preflight checks..."

  have cargo \
    || die "cargo not found. Install Rust and cargo: https://rustup.rs"

  cargo make --version >/dev/null 2>&1 \
    || die "cargo-make not found or not working. Fix: cargo install cargo-make --version =0.37.24 --locked"

  have claude \
    || die "claude CLI not found. Install Claude Code: https://docs.claude.com/en/docs/claude-code"

  log "Preflight OK: cargo, cargo-make, claude all present."
}

build() {
  log "Building plugin binaries via 'cargo make package'..."
  cargo make package \
    || die "'cargo make package' failed. See output above."

  [ -s "plugin/bin/obscura-wrapper" ] \
    || die "plugin/bin/obscura-wrapper is missing or empty after build."
  [ -s "plugin/bin/obscura" ] \
    || die "plugin/bin/obscura is missing or empty after build."

  log "Build OK: plugin/bin/obscura-wrapper and plugin/bin/obscura present."
}

ensure_marketplace() {
  log "Checking marketplace registration..."

  local list_output
  list_output="$(claude plugin marketplace list 2>&1)" || true

  if printf '%s\n' "$list_output" | grep -q "gatewaynode"; then
    log "Marketplace 'gatewaynode' already registered. Skipping."
    return
  fi

  log "Registering marketplace 'gatewaynode' from $REPO_ROOT (scope=$SCOPE)..."
  if ! claude plugin marketplace add "$REPO_ROOT" --scope "$SCOPE"; then
    log "'claude plugin marketplace add' returned non-zero; re-checking marketplace list..."
    local recheck
    recheck="$(claude plugin marketplace list 2>&1)" || true
    printf '%s\n' "$recheck" | grep -q "gatewaynode" \
      || die "Failed to register marketplace 'gatewaynode'."
    log "Marketplace 'gatewaynode' present on re-check; continuing."
  fi
}

ensure_plugin() {
  log "Checking plugin installation..."

  local plugin_list
  plugin_list="$(claude plugin list 2>&1)" || true

  if printf '%s\n' "$plugin_list" | grep -q "obscura-wrapper"; then
    log "Plugin 'obscura-wrapper' already installed. Skipping."
    log "To refresh binaries/config: cargo make package && claude plugin update obscura-wrapper"
    return
  fi

  log "Installing obscura-wrapper@gatewaynode (scope=$SCOPE)..."
  claude plugin install "obscura-wrapper@gatewaynode" --scope "$SCOPE" \
    || die "Failed to install obscura-wrapper@gatewaynode."
}

verify() {
  log "Verifying installation via 'claude plugin list'..."

  local final_list status_line
  final_list="$(claude plugin list 2>&1)" || die "'claude plugin list' failed."

  printf '%s\n' "$final_list"

  printf '%s\n' "$final_list" | grep -q "obscura-wrapper@gatewaynode" \
    || die "obscura-wrapper@gatewaynode not found in 'claude plugin list' output after install."

  # Presence is NOT enough: a plugin whose manifest/hooks fail to load still
  # appears in the list, with 'Status: ✘ failed to load'. This is a security
  # control (the WebFetch-deny guardrail lives in the plugin's hooks), so we
  # must confirm it actually LOADED — verifying fail-closed, not fail-open.
  # Extract the Status line from our plugin's stanza (first Status: after the id).
  status_line="$(printf '%s\n' "$final_list" | awk '
    /obscura-wrapper@gatewaynode/ { inblock = 1; next }
    inblock && /Status:/ { print; exit }
  ')"

  case "$status_line" in
    *enabled*)
      log "SUCCESS: obscura-wrapper enabled at scope '$SCOPE'."
      log "WebFetch calls in Claude Code will now be routed through Obscura." ;;
    *)
      die "Plugin is installed but did NOT load (status: ${status_line:-<none found>}). The WebFetch guardrail is not active. Inspect with 'claude plugin list'; a stale cache can often be cleared with 'claude plugin update obscura-wrapper' or an uninstall + re-run." ;;
  esac
}

# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

main() {
  SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  REPO_ROOT="$SCRIPT_DIR"
  cd "$REPO_ROOT"

  pick_scope
  preflight
  build
  ensure_marketplace
  ensure_plugin
  verify
}

REPO_ROOT=""
main "$@"
