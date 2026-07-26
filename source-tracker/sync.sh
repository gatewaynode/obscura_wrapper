#!/usr/bin/env bash
# sync.sh — read-only upstream tracking report.
#
# Fetches the pristine clone at source-tracker/obscura/ and reports drift
# against the current pin, patch health, and divergence between the clone
# and the vendored src-obscura/ tree. Never advances the pin, never writes
# to src-obscura/, never mutates the clone's working tree or HEAD.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: sync.sh [-h|--help]

Read-only status report for upstream tracking:
  1. current pin (source-tracker/obscura HEAD)
  2. upstream head (origin/main, after `git fetch`)
  3. commits behind, with a capped one-line log
  4. whether each patch in source-tracker/patches/ still applies cleanly
     to the current pinned pristine tree
  5. drift between source-tracker/obscura/ and src-obscura/, flagging any
     files that differ beyond what the tracked patches touch

This script performs exactly one network action (`git fetch origin` in the
clone) and otherwise only reads. It never advances the pin, never modifies
src-obscura/, and never changes the clone's checked-out commit. Advancing
the pin is a manual checkpoint decision — see the closing note in the
script's output.
EOF
}

for a in "$@"; do
    case "$a" in
        -h|--help) usage; exit 0 ;;
        *) echo "sync.sh: unknown argument: $a" >&2; usage >&2; exit 1 ;;
    esac
done

# --- resolve repo root from script location -------------------------------
# script lives at source-tracker/sync.sh -> repo root is one up.
SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd "${SCRIPT_DIR}/.." && pwd)

CLONE_DIR="${REPO_ROOT}/source-tracker/obscura"
VENDOR_DIR="${REPO_ROOT}/src-obscura"
PATCHES_DIR="${REPO_ROOT}/source-tracker/patches"

exit_status=0
LOG_LIMIT=20

echo "=== sync.sh: upstream tracking report ==="
echo

# --- 0. sanity: clone exists and is a git repo -----------------------------
if [ ! -d "${CLONE_DIR}" ] || ! git -C "${CLONE_DIR}" rev-parse --git-dir >/dev/null 2>&1; then
    cat >&2 <<EOF
sync.sh: ERROR: ${CLONE_DIR} is missing or not a git repository.

source-tracker/obscura/ is git-ignored and must be cloned locally:
    git clone https://github.com/h4ckf0r0day/obscura.git "${CLONE_DIR}"
    git -C "${CLONE_DIR}" checkout <pinned-commit>

See source-tracker/README.md for the current pin.
EOF
    exit 1
fi

# --- 1. fetch (only network action) ----------------------------------------
echo "--- fetch ---"
fetch_ok=1
if git -C "${CLONE_DIR}" fetch --quiet origin; then
    echo "fetched origin OK"
else
    echo "WARNING: git fetch origin failed (offline?) — reporting local state only" >&2
    fetch_ok=0
    exit_status=1
fi
echo

# --- 2. current pin ----------------------------------------------------------
echo "--- current pin ---"
pin_sha=$(git -C "${CLONE_DIR}" rev-parse HEAD)
pin_subject=$(git -C "${CLONE_DIR}" log -1 --format=%s HEAD)
echo "pin: ${pin_sha:0:12} ${pin_subject}"
echo

# --- 3. upstream head --------------------------------------------------------
echo "--- upstream head ---"
upstream_ref=""
if git -C "${CLONE_DIR}" rev-parse --verify -q origin/HEAD >/dev/null; then
    upstream_ref="origin/HEAD"
elif git -C "${CLONE_DIR}" rev-parse --verify -q origin/main >/dev/null; then
    upstream_ref="origin/main"
fi

if [ -z "${upstream_ref}" ]; then
    echo "upstream: UNKNOWN (neither origin/HEAD nor origin/main resolvable)" >&2
    exit_status=1
else
    upstream_sha=$(git -C "${CLONE_DIR}" rev-parse "${upstream_ref}")
    upstream_subject=$(git -C "${CLONE_DIR}" log -1 --format=%s "${upstream_ref}")
    echo "upstream (${upstream_ref}): ${upstream_sha:0:12} ${upstream_subject}"
fi
echo

# --- 4. commits behind --------------------------------------------------------
echo "--- commits behind ---"
if [ -n "${upstream_ref}" ]; then
    behind_count=$(git -C "${CLONE_DIR}" rev-list --count HEAD.."${upstream_ref}")
    echo "behind: ${behind_count}"
    if [ "${behind_count}" -gt 0 ]; then
        total_lines=$(git -C "${CLONE_DIR}" log --oneline --no-decorate HEAD.."${upstream_ref}" | wc -l | tr -d ' ')
        git -C "${CLONE_DIR}" log --oneline --no-decorate HEAD.."${upstream_ref}" | head -n "${LOG_LIMIT}"
        if [ "${total_lines}" -gt "${LOG_LIMIT}" ]; then
            echo "... (truncated: showing ${LOG_LIMIT} of ${total_lines} commits)"
        fi
    fi
else
    echo "behind: UNKNOWN (no upstream ref resolved)"
fi
echo

# --- 5. patch health against current pin -------------------------------------
echo "--- patch health (against current pin) ---"
patches=()
for p in "${PATCHES_DIR}"/[0-9][0-9][0-9][0-9]-*.patch; do
    [ -e "$p" ] || continue
    patches+=("$p")
done

if [ ${#patches[@]} -eq 0 ]; then
    echo "no patches found in ${PATCHES_DIR}"
else
    IFS=$'\n' patches=($(printf '%s\n' "${patches[@]}" | sort))
    unset IFS
    for patch in "${patches[@]}"; do
        name=$(basename "${patch}")
        if git -C "${CLONE_DIR}" apply --check -p1 "${patch}" >/dev/null 2>&1; then
            echo "OK: ${name}"
        else
            echo "WOULD-FAIL: ${name} (patch is rotting against the current pin)"
            exit_status=1
        fi
    done
fi
echo

# --- 6. drift between clone and src-obscura ----------------------------------
echo "--- drift: source-tracker/obscura vs src-obscura ---"
if [ ! -d "${VENDOR_DIR}" ]; then
    echo "WARNING: ${VENDOR_DIR} does not exist; cannot compare." >&2
    exit_status=1
else
    # Expected touched files = union of all patches' target paths.
    expected_files_raw=""
    for patch in "${patches[@]}"; do
        expected_files_raw="${expected_files_raw}$(grep -E '^\+\+\+ b/' "${patch}" | sed 's#^+++ b/##')
"
    done
    expected_files=$(printf '%s\n' "${expected_files_raw}" | grep -v '^$' | sort -u)

    diff_output=$(diff -rq --exclude=.git --exclude=target "${CLONE_DIR}" "${VENDOR_DIR}" || true)

    if [ -z "${diff_output}" ]; then
        echo "no differences (unexpected if any patch is applied — verify patch health above)"
    else
        echo "${diff_output}"
        echo
        echo "expected differing files (per tracked patches):"
        if [ -n "${expected_files}" ]; then
            printf '  %s\n' ${expected_files}
        else
            echo "  (none — no patches tracked)"
        fi

        # Extract actual differing relative paths from diff -rq lines of the
        # form: "Files A/x and B/x differ" (only-in-one-side lines are
        # already unexpected divergence by construction).
        actual_differing=$(printf '%s\n' "${diff_output}" | sed -n \
            -e "s#^Files ${CLONE_DIR}/\(.*\) and ${VENDOR_DIR}/.* differ\$#\1#p")
        only_in_one=$(printf '%s\n' "${diff_output}" | grep -E '^Only in' || true)

        unexpected=0
        if [ -n "${only_in_one}" ]; then
            echo
            echo "UNEXPECTED: files present on only one side:"
            echo "${only_in_one}"
            unexpected=1
        fi
        for f in ${actual_differing}; do
            if ! printf '%s\n' "${expected_files}" | grep -qx "${f}"; then
                echo
                echo "UNEXPECTED: ${f} differs but is not touched by any tracked patch."
                unexpected=1
            fi
        done

        if [ "${unexpected}" -eq 1 ]; then
            echo
            echo "FLAG: divergence beyond tracked patches — src-obscura/ may have been" >&2
            echo "hand-edited outside the patch system. This is a checkpoint concern." >&2
            exit_status=1
        fi
    fi
fi
echo

# --- closing note --------------------------------------------------------------
cat <<'EOF'
--- closing note ---
Advancing the pin (checking out a newer upstream commit and re-vendoring
src-obscura/) is a MANUAL CHECKPOINT decision — this script never does it.

Suggested workflow if advancing:
  1. Review the delta reported above.
  2. git -C source-tracker/obscura checkout <new-commit>
  3. Re-copy the pristine tree into src-obscura/ (excluding .git, target).
  4. Run source-tracker/patches/apply.sh to re-apply tracked patches.
  5. Rebuild and retest before committing the new pin.
EOF

if [ "${fetch_ok}" -eq 0 ]; then
    echo
    echo "sync.sh: exiting nonzero — fetch failed earlier; report above is local-only." >&2
fi

exit "${exit_status}"
