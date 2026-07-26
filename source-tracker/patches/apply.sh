#!/usr/bin/env bash
# apply.sh — (re-)apply all upstream patches in source-tracker/patches/ to a
# target tree. Fail-closed and idempotent: a patch that neither applies
# cleanly nor is already present aborts the run immediately.
#
# Usage:
#   apply.sh [TARGET_DIR] [--target DIR] [--check|--dry-run] [-h|--help]
#
# Default TARGET_DIR is src-obscura (relative to the repo root).
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: apply.sh [TARGET_DIR] [--target DIR] [--check|--dry-run] [-h|--help]

(Re-)apply all patches in source-tracker/patches/ (NNNN-*.patch, sorted
ascending) to TARGET_DIR using strict `git apply` (no fuzz).

For each patch, in order:
  - if it applies cleanly            -> apply it, report "applied"
  - else if already applied (reverse check succeeds) -> report "already
    applied (skipped)", do not touch the tree
  - else                             -> fail closed: print diagnostics and
    exit nonzero immediately, without touching later patches

Options:
  TARGET_DIR       Target tree to patch. Default: src-obscura.
  --target DIR     Same, as a flag.
  --check, --dry-run
                    Only run the --check phase for every patch (would-apply /
                    already-applied / WOULD-FAIL). Never mutates the target.
                    Reports on all patches before exiting; exits nonzero if
                    any patch would fail.
  -h, --help        Show this help.
EOF
}

# --- resolve repo root from script location -------------------------------
# script lives at source-tracker/patches/apply.sh -> repo root is two up.
SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd "${SCRIPT_DIR}/../.." && pwd)
PATCHES_DIR="${REPO_ROOT}/source-tracker/patches"

# --- parse args -------------------------------------------------------------
target_arg=""
dry_run=0

while [ $# -gt 0 ]; do
    case "$1" in
        -h|--help)
            usage
            exit 0
            ;;
        --check|--dry-run)
            dry_run=1
            shift
            ;;
        --target)
            if [ $# -lt 2 ]; then
                echo "apply.sh: --target requires an argument" >&2
                exit 1
            fi
            target_arg="$2"
            shift 2
            ;;
        --target=*)
            target_arg="${1#--target=}"
            shift
            ;;
        -*)
            echo "apply.sh: unknown option: $1" >&2
            usage >&2
            exit 1
            ;;
        *)
            if [ -n "${target_arg}" ]; then
                echo "apply.sh: target given twice ('${target_arg}' and '$1')" >&2
                exit 1
            fi
            target_arg="$1"
            shift
            ;;
    esac
done

if [ -z "${target_arg}" ]; then
    target_arg="src-obscura"
fi

# Resolve target to an absolute path relative to REPO_ROOT if not already
# absolute. Error out if it doesn't exist (cd+pwd both proves existence and
# canonicalizes without relying on realpath, which stock macOS lacks).
case "${target_arg}" in
    /*) candidate="${target_arg}" ;;
    *)  candidate="${REPO_ROOT}/${target_arg}" ;;
esac

if [ ! -d "${candidate}" ]; then
    echo "apply.sh: target directory does not exist: ${candidate}" >&2
    exit 1
fi

TARGET=$(cd "${candidate}" && pwd)

# `git apply --directory=` rejects an absolute directory outright ("invalid
# path"): it string-prefixes the patch's internal paths with the directory
# value and then requires the result to be a relative path resolved against
# cwd. It also does not require TARGET (or cwd) to be inside a git repo at
# all. So we cd into TARGET's parent and pass only its basename as
# --directory; the patch file itself is passed by absolute path, which is
# unaffected by this restriction.
TARGET_PARENT=$(dirname "${TARGET}")
TARGET_BASE=$(basename "${TARGET}")

# git_apply ARGS... PATCH
#   Runs `git apply ARGS... --directory="$TARGET_BASE" PATCH` with cwd set to
#   TARGET_PARENT, in a subshell so the script's own cwd is untouched.
git_apply() {
    ( cd "${TARGET_PARENT}" && git apply "$@" --directory="${TARGET_BASE}" )
}

# --- gather patches ----------------------------------------------------------
# Glob explicitly so we control sort order (BSD sort has no exotic needs
# here; plain ascending string sort matches NNNN- ordering).
patches=()
for p in "${PATCHES_DIR}"/[0-9][0-9][0-9][0-9]-*.patch; do
    [ -e "$p" ] || continue
    patches+=("$p")
done

if [ ${#patches[@]} -eq 0 ]; then
    echo "apply.sh: no patches found in ${PATCHES_DIR}; nothing to do."
    exit 0
fi

IFS=$'\n' patches=($(printf '%s\n' "${patches[@]}" | sort))
unset IFS

applied_count=0
already_count=0
fail_count=0

if [ "${dry_run}" -eq 1 ]; then
    echo "apply.sh: dry-run (--check) against target=${TARGET}"
    for patch in "${patches[@]}"; do
        name=$(basename "${patch}")
        check_err=$(git_apply --check -p1 "${patch}" 2>&1) && {
            echo "  would-apply: ${name}"
            applied_count=$((applied_count + 1))
            continue
        }
        if git_apply --check --reverse -p1 "${patch}" >/dev/null 2>&1; then
            echo "  already-applied: ${name}"
            already_count=$((already_count + 1))
        else
            echo "  WOULD-FAIL: ${name}"
            echo "${check_err}" | sed 's/^/    /'
            fail_count=$((fail_count + 1))
        fi
    done
    echo "apply.sh (dry-run): ${applied_count} would-apply, ${already_count} already-present, ${fail_count} would-fail, target=${TARGET}"
    if [ "${fail_count}" -gt 0 ]; then
        exit 1
    fi
    exit 0
fi

for patch in "${patches[@]}"; do
    name=$(basename "${patch}")
    if git_apply --check -p1 "${patch}" 2>/dev/null; then
        git_apply -p1 "${patch}"
        echo "apply.sh: applied ${name}"
        applied_count=$((applied_count + 1))
        continue
    fi

    if git_apply --check --reverse -p1 "${patch}" >/dev/null 2>&1; then
        echo "apply.sh: already applied (skipped) ${name}"
        already_count=$((already_count + 1))
        continue
    fi

    # Fail closed: neither forward nor reverse check succeeded.
    echo "apply.sh: ERROR: ${name} neither applies cleanly nor is already applied." >&2
    echo "apply.sh: --check diagnostics for ${name}:" >&2
    git_apply --check -p1 "${patch}" 2>&1 | sed 's/^/    /' >&2 || true
    echo "apply.sh: aborting; no further patches attempted; target left as-is for this patch." >&2
    exit 1
done

echo "apply.sh: ${applied_count} applied, ${already_count} already-present, target=${TARGET}"
