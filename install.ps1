<#
.SYNOPSIS
    Installer for the obscura-wrapper Claude Code plugin (Windows / PowerShell).

.DESCRIPTION
    *** UNTESTED ON WINDOWS ***
    This script is a faithful mirror of install.sh, written for PowerShell,
    but it has not been run or verified on a Windows machine. Review it
    before trusting it in a production install. In particular see the
    caveat in Build-Plugin below about the `cargo make package` task using
    a Unix-style `cp` in Makefile.toml, which may not behave as expected
    on Windows.

    What this does, in order:
      1. Resolves scope (user/global, project, or local) from a switch, or
         by prompting interactively, or fails closed if neither is possible.
      2. Preflights required tools: cargo, cargo-make, claude CLI.
      3. Builds the plugin binaries via `cargo make package` (run from the
         repo root) and asserts the packaged binaries exist and are
         non-empty.
      4. Registers the `gatewaynode` marketplace with the Claude Code CLI
         (idempotent — skipped if already registered).
      5. Installs `obscura-wrapper@gatewaynode` via the Claude Code CLI
         (idempotent — skipped if already installed).
      6. Verifies via `claude plugin list` that the plugin is present and
         prints a success message.

    Design note: this script never edits settings.json (global, project, or
    local) directly. All plugin/marketplace state is owned and mutated
    exclusively via the `claude plugin ...` subcommands.

.PARAMETER Global
    Install for all sessions (Claude Code CLI scope: user).

.PARAMETER Project
    Install for this repo only (Claude Code CLI scope: project).

.PARAMETER Scope
    Explicit scope: user, project, or local.

.EXAMPLE
    .\install.ps1 -Global

.EXAMPLE
    .\install.ps1 -Project

.EXAMPLE
    .\install.ps1 -Scope local

.NOTES
    Safe to re-run: every step is idempotent. Does not edit settings.json.
    Untested on Windows — please report issues.
#>

[CmdletBinding()]
param(
    [switch]$Global,
    [switch]$Project,
    [string]$Scope,
    [Alias('?')]
    [switch]$Help
)

$ErrorActionPreference = 'Stop'

$Prefix = '[install]'

function Write-InstallLog {
    param([string]$Message)
    Write-Host "$Prefix $Message"
}

function Invoke-Die {
    param([string]$Message)
    Write-Host "$Prefix ERROR: $Message" -ForegroundColor Red
    exit 1
}

function Test-HaveCommand {
    param([string]$Name)
    return [bool](Get-Command $Name -ErrorAction SilentlyContinue)
}

function Show-Usage {
    @"
Usage: install.ps1 [-Global | -Project | -Scope <user|project|local>] [-Help]

Installs the obscura-wrapper Claude Code plugin (marketplace: gatewaynode).

Options:
  -Global             Install for all sessions (Claude Code CLI scope: user)
  -Project            Install for this repo only (Claude Code CLI scope: project)
  -Scope <SCOPE>      Explicit scope: user, project, or local
  -Help, -?           Show this help and exit

If no scope switch is given and this is an interactive session, you will be
prompted to choose. In non-interactive contexts a scope switch is required —
the script refuses to guess.

This script does not edit settings.json. It builds the plugin binaries via
`cargo make package` and drives installation entirely through the
`claude plugin ...` CLI subcommands.

*** UNTESTED ON WINDOWS ***
"@ | Write-Host
}

if ($Help) {
    Show-Usage
    exit 0
}

# ---------------------------------------------------------------------------
# Functions
# ---------------------------------------------------------------------------

function Resolve-InstallScope {
    if ($Global -and $Project) {
        Invoke-Die "Both -Global and -Project were given; pass only one (or use -Scope)."
    }

    if ($Scope) {
        if ($Scope -notin @('user', 'project', 'local')) {
            Invoke-Die "Invalid -Scope value '$Scope' (expected user|project|local)."
        }
        Write-InstallLog "Scope: $Scope (from -Scope)"
        return $Scope
    }

    if ($Global) {
        Write-InstallLog "Scope: user (from -Global)"
        return 'user'
    }

    if ($Project) {
        Write-InstallLog "Scope: project (from -Project)"
        return 'project'
    }

    # No scope switch given. Only prompt if this looks like an interactive session.
    $isInteractive = [Environment]::UserInteractive -and ($Host.UI -and $Host.UI.RawUI) -and (-not [Console]::IsInputRedirected)

    if ($isInteractive) {
        Write-InstallLog "No scope switch given."
        $answer = Read-Host "$Prefix Install for (g)lobal/all sessions or (p)roject/this repo only? [g/p]"
        switch -Regex ($answer) {
            '^(g|G|global)$'  { Write-InstallLog "Scope: user (from prompt)"; return 'user' }
            '^(p|P|project)$' { Write-InstallLog "Scope: project (from prompt)"; return 'project' }
            default           { Invoke-Die "Unrecognized answer '$answer'. Rerun with -Global or -Project." }
        }
    } else {
        Invoke-Die "No scope specified and session is not interactive. Pass -Global or -Project (or -Scope <user|project|local>)."
    }
}

function Invoke-Preflight {
    Write-InstallLog "Running preflight checks..."

    if (-not (Test-HaveCommand 'cargo')) {
        Invoke-Die "cargo not found. Install Rust and cargo: https://rustup.rs"
    }

    try {
        cargo make --version | Out-Null
    } catch {
        Invoke-Die "cargo-make not found or not working. Fix: cargo install cargo-make --version =0.37.24 --locked"
    }

    if (-not (Test-HaveCommand 'claude')) {
        Invoke-Die "claude CLI not found. Install Claude Code: https://docs.claude.com/en/docs/claude-code"
    }

    Write-InstallLog "Preflight OK: cargo, cargo-make, claude all present."
}

function Build-Plugin {
    Write-InstallLog "Building plugin binaries via 'cargo make package'..."

    # NOTE (Windows caveat, untested): the `package` task in Makefile.toml
    # currently uses a Unix-style `cp` to copy binaries into plugin/bin/.
    # On Windows this may fail or no-op depending on the shell cargo-make
    # invokes. If the build "succeeds" but no binaries appear below, this
    # is the first place to look — the task likely needs a Windows-aware
    # copy step (e.g. `cp -Force` via pwsh, or `Copy-Item`).
    cargo make package
    if ($LASTEXITCODE -ne 0) {
        Invoke-Die "'cargo make package' failed. See output above."
    }

    # On Windows, binaries are likely produced with a .exe suffix. Accept
    # either form, since the Makefile.toml packaging step may or may not
    # have been adjusted for Windows yet (see note above).
    $wrapperCandidates = @('plugin/bin/obscura-wrapper', 'plugin/bin/obscura-wrapper.exe')
    $obscuraCandidates = @('plugin/bin/obscura', 'plugin/bin/obscura.exe')

    $wrapperPath = $wrapperCandidates | Where-Object { Test-Path $_ -PathType Leaf } | Select-Object -First 1
    $obscuraPath = $obscuraCandidates | Where-Object { Test-Path $_ -PathType Leaf } | Select-Object -First 1

    if (-not $wrapperPath -or (Get-Item $wrapperPath).Length -eq 0) {
        Invoke-Die "Neither plugin/bin/obscura-wrapper nor plugin/bin/obscura-wrapper.exe was found (or it is empty) after build. This may be the Windows `cp`-in-Makefile.toml issue noted in this script's comments — check Makefile.toml's package task for Windows compatibility."
    }
    if (-not $obscuraPath -or (Get-Item $obscuraPath).Length -eq 0) {
        Invoke-Die "Neither plugin/bin/obscura nor plugin/bin/obscura.exe was found (or it is empty) after build. This may be the Windows `cp`-in-Makefile.toml issue noted in this script's comments — check Makefile.toml's package task for Windows compatibility."
    }

    Write-InstallLog "Build OK: $wrapperPath and $obscuraPath present."
}

function Register-Marketplace {
    param([string]$InstallScope, [string]$RepoRoot)

    Write-InstallLog "Checking marketplace registration..."

    $listOutput = ''
    try {
        $listOutput = (claude plugin marketplace list 2>&1) -join "`n"
    } catch {
        $listOutput = ''
    }

    if ($listOutput -match 'gatewaynode') {
        Write-InstallLog "Marketplace 'gatewaynode' already registered. Skipping."
        return
    }

    Write-InstallLog "Registering marketplace 'gatewaynode' from $RepoRoot (scope=$InstallScope)..."
    $addSucceeded = $true
    try {
        claude plugin marketplace add "$RepoRoot" --scope "$InstallScope"
        if ($LASTEXITCODE -ne 0) { $addSucceeded = $false }
    } catch {
        $addSucceeded = $false
    }

    if (-not $addSucceeded) {
        Write-InstallLog "'claude plugin marketplace add' returned non-zero; re-checking marketplace list..."
        $recheck = ''
        try {
            $recheck = (claude plugin marketplace list 2>&1) -join "`n"
        } catch {
            $recheck = ''
        }
        if ($recheck -notmatch 'gatewaynode') {
            Invoke-Die "Failed to register marketplace 'gatewaynode'."
        }
        Write-InstallLog "Marketplace 'gatewaynode' present on re-check; continuing."
    }
}

function Install-ObscuraPlugin {
    param([string]$InstallScope)

    Write-InstallLog "Checking plugin installation..."

    $pluginList = ''
    try {
        $pluginList = (claude plugin list 2>&1) -join "`n"
    } catch {
        $pluginList = ''
    }

    if ($pluginList -match 'obscura-wrapper') {
        Write-InstallLog "Plugin 'obscura-wrapper' already installed. Skipping."
        Write-InstallLog "To refresh binaries/config: cargo make package; claude plugin update obscura-wrapper"
        return
    }

    Write-InstallLog "Installing obscura-wrapper@gatewaynode (scope=$InstallScope)..."
    claude plugin install "obscura-wrapper@gatewaynode" --scope "$InstallScope"
    if ($LASTEXITCODE -ne 0) {
        Invoke-Die "Failed to install obscura-wrapper@gatewaynode."
    }
}

function Confirm-Installation {
    param([string]$InstallScope)

    Write-InstallLog "Verifying installation via 'claude plugin list'..."

    $finalList = ''
    try {
        $finalList = (claude plugin list 2>&1) -join "`n"
    } catch {
        Invoke-Die "'claude plugin list' failed."
    }

    Write-Host $finalList

    if ($finalList -notmatch 'obscura-wrapper@gatewaynode') {
        Invoke-Die "obscura-wrapper@gatewaynode not found in 'claude plugin list' output after install."
    }

    # Presence is NOT enough: a plugin whose manifest/hooks fail to load still
    # appears in the list with 'Status: X failed to load'. This is a security
    # control (the WebFetch-deny guardrail lives in the plugin's hooks), so we
    # confirm it actually LOADED — verifying fail-closed, not fail-open.
    $statusMatch = [regex]::Match($finalList, 'obscura-wrapper@gatewaynode[\s\S]*?Status:\s*(?<status>.+)')
    $statusLine = if ($statusMatch.Success) { $statusMatch.Groups['status'].Value.Trim() } else { '' }

    if ($statusLine -notmatch 'enabled') {
        Invoke-Die "Plugin is installed but did NOT load (status: $(if ($statusLine) { $statusLine } else { '<none found>' })). The WebFetch guardrail is not active. Inspect with 'claude plugin list'; a stale cache can often be cleared with 'claude plugin update obscura-wrapper' or an uninstall + re-run."
    }

    Write-InstallLog "SUCCESS: obscura-wrapper enabled at scope '$InstallScope'."
    Write-InstallLog "WebFetch calls in Claude Code will now be routed through Obscura."
}

# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

function Main {
    $repoRoot = Split-Path -Parent $MyInvocation.PSCommandPath
    Set-Location $repoRoot

    $installScope = Resolve-InstallScope
    Invoke-Preflight
    Build-Plugin
    Register-Marketplace -InstallScope $installScope -RepoRoot $repoRoot
    Install-ObscuraPlugin -InstallScope $installScope
    Confirm-Installation -InstallScope $installScope
}

Main
