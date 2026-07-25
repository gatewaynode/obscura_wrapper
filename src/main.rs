mod config;
mod driver;
mod fetch;
mod policy;
mod proxy;
mod urlparse;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use config::LoadedConfig;
use fetch::{FetchError, FetchReport};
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
    /// Run the MCP stdio server. Not implemented until M3.
    Mcp,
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

fn cmd_fetch(url: &str, explicit: Option<PathBuf>, obscura_bin: Option<PathBuf>) -> ExitCode {
    let bin = match resolve_obscura_bin(obscura_bin) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("fetch error: {e}");
            return ExitCode::from(2);
        }
    };
    let loaded = load(&explicit);
    match fetch::run_fetch(&loaded, url, &bin) {
        Ok(report) => emit_report(url, &report),
        Err(e) => {
            eprintln!("fetch error: {e}");
            // Distinguish a policy denial (1) from an operational failure (2).
            match e {
                FetchError::Denied { .. } => ExitCode::from(1),
                _ => ExitCode::from(2),
            }
        }
    }
}

fn emit_report(url: &str, report: &FetchReport) -> ExitCode {
    use std::io::Write;
    // Metadata to stderr so stdout is clean, pipeable markdown.
    eprintln!("# url: {url}");
    eprintln!("# bytes: {}", report.markdown.len());
    eprintln!("# elapsed_ms: {}", report.elapsed.as_millis());
    eprintln!("# truncated: {}  timed_out: {}  exit_code: {:?}", report.truncated, report.timed_out, report.exit_code);
    eprintln!("# hosts_contacted:");
    for c in &report.contacted {
        let verdict = if c.allowed { "allow" } else { "deny " };
        eprintln!("#   [{verdict}] {}:{} — {}", c.host, c.port, c.detail);
    }
    if !report.stderr.trim().is_empty() {
        eprintln!("# obscura stderr: {}", report.stderr.trim());
    }
    let _ = std::io::stdout().write_all(&report.markdown);

    // A timeout or a non-zero/killed obscura is an operational failure even
    // when some markdown was captured — surface it in the exit code.
    if report.timed_out || report.exit_code != Some(0) {
        ExitCode::from(2)
    } else {
        ExitCode::from(0)
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Check { url, config } => cmd_check(&url, config),
        Command::Config { config } => cmd_config(config),
        Command::Fetch { url, config, obscura_bin } => cmd_fetch(&url, config, obscura_bin),
        Command::Mcp => {
            eprintln!("mcp: not implemented until M3");
            ExitCode::from(2)
        }
    }
}
