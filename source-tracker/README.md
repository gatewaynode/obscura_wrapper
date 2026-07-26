# source-tracker/

Upstream tracking for [Obscura](https://github.com/h4ckf0r0day/obscura),
kept separate from the vendored `src-obscura/` so the latter doesn't have to
carry a `.git` directory.

## Layout

- `obscura/` — pristine clone of upstream, git-ignored. Checked out at the
  current pin. Never edit by hand; it exists only to diff/sync against
  upstream. If missing, clone it:
  ```
  git clone https://github.com/h4ckf0r0day/obscura.git source-tracker/obscura
  git -C source-tracker/obscura checkout <pin>
  ```
- `patches/` — patch files tracked in this repo, applied on top of the
  pristine tree to produce `src-obscura/`. Convention per patch:
  - `NNNN-name.patch` — git-appliable unified diff (`-p1`, `a/`/`b/` prefixes).
  - `NNNN-name.md` — human rationale for the patch.
- `sync.sh`, `patches/apply.sh` — scripts, see below.

## Current pin

`e314b9b0f32fd5a9167cc7504f9961a5b61ea9cf` (`e314b9b`)

## Scripts

- `sync.sh` — read-only status report. Fetches the clone (its only network
  action), reports commits behind upstream, checks whether tracked patches
  still apply cleanly to the pinned tree, and diffs the clone against
  `src-obscura/` to flag any divergence beyond what the patches account for.
  Never advances the pin, never writes to `src-obscura/`.
  ```
  source-tracker/sync.sh
  ```
- `patches/apply.sh` — (re-)applies all tracked patches to a target tree
  (default `src-obscura/`). Fail-closed: a patch that neither applies
  cleanly nor is already applied aborts immediately, no partial state. Use
  `--check`/`--dry-run` to report without mutating anything.
  ```
  source-tracker/patches/apply.sh --check
  source-tracker/patches/apply.sh
  ```

## Advancing the pin

Advancing the pin is a **manual checkpoint decision**, not something either
script does. Review `sync.sh`'s delta, then: check out the new commit in
`source-tracker/obscura/`, re-copy the pristine tree into `src-obscura/`,
run `patches/apply.sh`, rebuild, and retest before committing.
