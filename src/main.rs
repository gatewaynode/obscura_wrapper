mod config;
mod driver;
mod fetch;
mod filters;
mod mcp;
mod pipeline;
mod policy;
mod proxy;
mod urlparse;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use config::{Config, LoadedConfig};
use fetch::FetchError;
use filters::FilterOutcome;
use policy::Verdict;

#[derive(Parser)]
#[command(name = "obscura-wrapper", about = "Policy-gated wrapper around the Obscura headless browser")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Dry-run policy evaluation for a URL; does not fetch anything.
    Check {
        url: String,
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Print the effective config and where it came from.
    Config {
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Fetch a URL through Obscura under the active guardrails. Markdown to
    /// stdout; a metadata block and any denial reason to stderr.
    Fetch {
        url: String,
        #[arg(long)]
        config: Option<PathBuf>,
        /// Path to the obscura binary. Defaults to the OBSCURA_BIN env var.
        #[arg(long)]
        obscura_bin: Option<PathBuf>,
    },
    /// Run the MCP stdio server: the model's only path to fetch web content
    /// once the plugin hook denies WebFetch. Fails closed like `fetch`;
    /// never returns a silent empty result on denial (see mcp.rs).
    Mcp {
        #[arg(long)]
        config: Option<PathBuf>,
        /// Path to the obscura binary. Defaults to the OBSCURA_BIN env var.
        #[arg(long)]
        obscura_bin: Option<PathBuf>,
    },
}

fn load(explicit: &Option<PathBuf>) -> LoadedConfig {
    match explicit {
        Some(path) => config::load_explicit(path),
        None => config::load(),
    }
}

fn cmd_check(url: &str, explicit: Option<PathBuf>) -> ExitCode {
    let loaded = load(&explicit);
    let broken = matches!(loaded, LoadedConfig::Broken { .. });
    match policy::evaluate(&loaded, url) {
        Verdict::Allow => {
            println!("ALLOW {url}");
            ExitCode::from(0)
        }
        Verdict::Deny { rule, reason } => {
            println!("DENY  {url}  rule={rule}  reason={reason}");
            if broken {
                ExitCode::from(2)
            } else {
                ExitCode::from(1)
            }
        }
    }
}

fn cmd_config(explicit: Option<PathBuf>) -> ExitCode {
    let loaded = load(&explicit);
    match loaded {
        LoadedConfig::Loaded { config, source } => {
            let where_from = match source {
                config::ConfigSource::File(p) => p.display().to_string(),
                config::ConfigSource::OrgNetworkStub => "org network config (stub, not configured)".to_string(),
            };
            println!("# source: {where_from}");
            print_toml(&config);
            ExitCode::from(0)
        }
        LoadedConfig::Defaults(config) => {
            println!("# source: built-in defaults");
            print_toml(&config);
            ExitCode::from(0)
        }
        LoadedConfig::Broken { source, error } => {
            println!("# source: BROKEN — {} ({error})", source.display());
            eprintln!("config error: {error}");
            ExitCode::from(2)
        }
    }
}

fn print_toml(config: &config::Config) {
    match toml::to_string_pretty(config) {
        Ok(s) => print!("{s}"),
        Err(e) => eprintln!("internal error serializing config: {e}"),
    }
}

/// Resolve the obscura binary: explicit --obscura-bin wins, else OBSCURA_BIN
/// from the environment. Absence is a hard error (fail closed), not a PATH
/// guess — we never want to exec an ambiguously-located browser binary.
fn resolve_obscura_bin(flag: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(p) = flag {
        return Ok(p);
    }
    match std::env::var_os("OBSCURA_BIN") {
        Some(v) if !v.is_empty() => Ok(PathBuf::from(v)),
        _ => Err("no obscura binary: pass --obscura-bin <path> or set OBSCURA_BIN".to_string()),
    }
}

/// Extract the effective Config out of a LoadedConfig that is known-good
/// (run_fetch already returned Ok, which is impossible for Broken — see
/// fetch.rs's own pre-flight match). Broken is handled defensively here
/// too rather than via unreachable!(), so a future refactor that loosens
/// that guarantee fails closed (exit 2) instead of panicking.
fn effective_config(loaded: &LoadedConfig) -> Option<&Config> {
    match loaded {
        LoadedConfig::Loaded { config, .. } => Some(config),
        LoadedConfig::Defaults(config) => Some(config),
        LoadedConfig::Broken { .. } => None,
    }
}

fn cmd_fetch(url: &str, explicit: Option<PathBuf>, obscura_bin: Option<PathBuf>) -> ExitCode {
    let bin = match resolve_obscura_bin(obscura_bin) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("fetch error: {e}");
            return ExitCode::from(2);
        }
    };
    let loaded = load(&explicit);
    let report = match fetch::run_fetch(&loaded, url, &bin, None) {
        Ok(report) => report,
        Err(e) => {
            eprintln!("fetch error: {e}");
            // Distinguish a policy denial (1) from an operational failure (2).
            return match e {
                FetchError::Denied { .. } => ExitCode::from(1),
                _ => ExitCode::from(2),
            };
        }
    };

    // A successful run_fetch guarantees a non-Broken config; handled
    // defensively (fail closed) rather than assumed via unwrap/unreachable.
    let Some(config) = effective_config(&loaded) else {
        eprintln!("fetch error: config became broken after a successful fetch (unreachable in practice)");
        return ExitCode::from(2);
    };

    // The single choke point (PRD G4): every byte of markdown passes
    // through the filter chain before any of it reaches stdout.
    match pipeline::process(url, report, config) {
        Ok(FilterOutcome::Delivered { doc, filters_applied }) => emit_delivered(url, &doc, &filters_applied),
        Ok(FilterOutcome::Blocked { by, reason, filters_applied }) => {
            // No stdout content on a block — the caller must never see
            // partial/untrusted markdown from a refused fetch.
            eprintln!("fetch blocked by filter [{by}]: {reason}");
            eprintln!("# filters_applied: {filters_applied:?}");
            ExitCode::from(1)
        }
        Err(build_err) => {
            // Unknown filter name in config: fail closed, no stdout.
            eprintln!("fetch error: filter chain misconfigured: {build_err}");
            ExitCode::from(2)
        }
    }
}

fn emit_delivered(url: &str, doc: &pipeline::RetrievedDoc, filters_applied: &[String]) -> ExitCode {
    use std::io::Write;
    // Metadata to stderr so stdout is clean, pipeable markdown.
    eprintln!("# url: {url}");
    eprintln!("# final_url: {:?}", doc.final_url);
    eprintln!("# title: {:?}", doc.title);
    eprintln!("# http_status: {:?}", doc.http_status);
    eprintln!("# bytes: {}", doc.bytes());
    eprintln!("# elapsed_ms: {}", doc.elapsed_ms);
    eprintln!("# truncated: {}  timed_out: {}  exit_code: {:?}", doc.truncated, doc.timed_out, doc.exit_code);
    eprintln!("# filters_applied: {filters_applied:?}");
    eprintln!("# hosts_contacted:");
    for c in &doc.hosts_contacted {
        let verdict = if c.allowed { "allow" } else { "deny " };
        eprintln!("#   [{verdict}] {}:{} — {}", c.host, c.port, c.detail);
    }
    if !doc.obscura_stderr.trim().is_empty() {
        eprintln!("# obscura stderr: {}", doc.obscura_stderr.trim());
    }
    let _ = std::io::stdout().write_all(doc.markdown.as_bytes());

    // A timeout or a non-zero/killed obscura is an operational failure even
    // when some markdown was captured — surface it in the exit code.
    if doc.timed_out || doc.exit_code != Some(0) {
        ExitCode::from(2)
    } else {
        ExitCode::from(0)
    }
}

fn cmd_mcp(explicit: Option<PathBuf>, obscura_bin: Option<PathBuf>) -> ExitCode {
    let bin = match resolve_obscura_bin(obscura_bin) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("mcp error: {e}");
            return ExitCode::from(2);
        }
    };
    let service = mcp::WrapperFetchService { explicit_config: explicit, obscura_bin: bin };
    match mcp::serve(&service) {
        Ok(()) => ExitCode::from(0),
        Err(e) => {
            eprintln!("mcp error: {e}");
            ExitCode::from(2)
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Check { url, config } => cmd_check(&url, config),
        Command::Config { config } => cmd_config(config),
        Command::Fetch { url, config, obscura_bin } => cmd_fetch(&url, config, obscura_bin),
        Command::Mcp { config, obscura_bin } => cmd_mcp(config, obscura_bin),
    }
}
