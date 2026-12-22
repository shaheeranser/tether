//! Thin CLI and read-only stdio MCP shim binary (`tether`).

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use tether_cli::adapters::InjectionMode;
use tether_cli::client::{DaemonClient, default_socket_path};
use tether_cli::commands::CommandError;
use tether_cli::commands::head::{HeadFormat, run_head};
use tether_cli::commands::init::{InitOptions, render_init, run_init};
use tether_cli::commands::link::run_link;
use tether_cli::commands::status::{render_status, run_status};
use tether_cli::mcp::TetherMcpServer;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(
    name = "tether",
    version,
    about = "Thin CLI and read-only stdio MCP shim for the Tether local context engine"
)]
struct Cli {
    /// Override the `tetherd` Unix domain socket path.
    #[arg(long, global = true)]
    socket: Option<PathBuf>,

    /// Override the working directory used to resolve the git worktree.
    #[arg(long, global = true)]
    path: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Initialize Tether excludes and turn-1 harness enforcement in the current git repo.
    Init {
        /// Optional pre-repo global session ID to link to this repository.
        #[arg(long)]
        link: Option<String>,

        /// Explicit harness IDs to configure (auto-detects when omitted).
        #[arg(long = "harness")]
        harnesses: Vec<String>,

        /// Turn-1 injection mode (`auto` follows OD-02 per-harness defaults).
        #[arg(long, value_enum, default_value_t = CliInjectionMode::Auto)]
        mode: CliInjectionMode,
    },
    /// Link a global session ID to the current git repository.
    Link {
        /// Session ID to bind to the current project.
        session_id: String,
    },
    /// Print compiled `.tether/HEAD.md` for the current branch (with offline disk fallback).
    Head {
        /// Output envelope format for runtime hooks.
        #[arg(long, value_enum, default_value_t = CliHeadFormat::Plain)]
        format: CliHeadFormat,

        /// Shorthand for `--format json`.
        #[arg(long)]
        json: bool,

        /// Optional branch override passed to `tetherd`.
        #[arg(long)]
        branch: Option<String>,
    },
    /// Show `tetherd` health, indexed counts, active branch, and detected harness adapters.
    Status,
    /// List indexed sessions (use `--unlinked` to find pre-repo web brainstorms to link).
    Sessions {
        /// Only show sessions with no linked repository (`project_id IS NULL`).
        #[arg(long)]
        unlinked: bool,
        /// Maximum number of sessions to display.
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Manage optional `tetherd` user service supervision (`OD-07`).
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
    /// Run the read-only stdio MCP server (`tether_search`, `tether_get_turns`).
    Mcp,
}

#[derive(Debug, Subcommand)]
enum DaemonAction {
    /// Install and print instructions for the `systemd --user` unit (`OD-07`).
    Install {
        /// Override path to the `tetherd` binary (defaults to sibling `tetherd` or `tetherd`).
        #[arg(long)]
        binary: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliInjectionMode {
    Auto,
    HookOnly,
    RuleOnly,
    Both,
}

impl From<CliInjectionMode> for InjectionMode {
    fn from(value: CliInjectionMode) -> Self {
        match value {
            CliInjectionMode::Auto => Self::Auto,
            CliInjectionMode::HookOnly => Self::HookOnly,
            CliInjectionMode::RuleOnly => Self::RuleOnly,
            CliInjectionMode::Both => Self::Both,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliHeadFormat {
    Plain,
    Json,
    Claude,
    Codex,
    Copilot,
    Gemini,
    Cursor,
}

impl From<CliHeadFormat> for HeadFormat {
    fn from(value: CliHeadFormat) -> Self {
        match value {
            CliHeadFormat::Plain => Self::Plain,
            CliHeadFormat::Json => Self::Json,
            CliHeadFormat::Claude => Self::Claude,
            CliHeadFormat::Codex => Self::Codex,
            CliHeadFormat::Copilot => Self::Copilot,
            CliHeadFormat::Gemini => Self::Gemini,
            CliHeadFormat::Cursor => Self::Cursor,
        }
    }
}

fn main() -> ExitCode {
    init_stderr_tracing();

    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "command failed");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), CommandError> {
    let socket_path = cli
        .socket
        .or_else(default_socket_path)
        .ok_or(CommandError::MissingSocketPath)?;
    let cwd = match cli.path {
        Some(path) => path,
        None => std::env::current_dir()?,
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let client = DaemonClient::new(socket_path);
    let mut stdout = io::stdout().lock();

    match cli.command {
        Commands::Init {
            link,
            harnesses,
            mode,
        } => {
            let report = run_init(
                &client,
                &cwd,
                home.as_deref(),
                &InitOptions {
                    link_session_id: link,
                    harnesses,
                    mode: mode.into(),
                },
            )?;
            stdout.write_all(render_init(&report).as_bytes())?;
        }
        Commands::Link { session_id } => {
            let result = run_link(&client, &cwd, &session_id)?;
            if result.linked {
                writeln!(
                    stdout,
                    "linked session {} to {}",
                    result.session_id, result.project_id
                )?;
            } else {
                writeln!(stdout, "session {} not found", result.session_id)?;
            }
        }
        Commands::Head {
            format,
            json,
            branch,
        } => {
            let effective_format = if json {
                HeadFormat::Json
            } else {
                format.into()
            };
            let output = run_head(&client, &cwd, branch, effective_format)?;
            stdout.write_all(output.rendered.as_bytes())?;
        }
        Commands::Status => {
            let report = run_status(&client, &cwd, home.as_deref())?;
            stdout.write_all(render_status(&report).as_bytes())?;
        }
        Commands::Sessions { unlinked, limit } => {
            let result = client.list_sessions(tether_core::ListSessionsParams {
                unlinked_only: unlinked,
                limit: Some(limit),
            })?;
            if result.sessions.is_empty() {
                writeln!(stdout, "no sessions found")?;
            } else {
                for s in result.sessions {
                    let branch = s.branch.as_deref().unwrap_or("-");
                    writeln!(
                        stdout,
                        "{}\t{}\t{}\t{}",
                        s.session_id, s.surface, branch, s.title
                    )?;
                }
            }
        }
        Commands::Daemon { action } => match action {
            DaemonAction::Install { binary } => {
                let exe = binary
                    .or_else(|| {
                        std::env::current_exe()
                            .ok()
                            .and_then(|p| p.parent().map(|d| d.join("tetherd")))
                            .filter(|p| p.exists())
                    })
                    .unwrap_or_else(|| PathBuf::from("tetherd"));
                let unit_dir = std::env::var_os("XDG_CONFIG_HOME")
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .or_else(|| home.as_ref().map(|h| h.join(".config")))
                    .ok_or(CommandError::MissingSocketPath)?
                    .join("systemd")
                    .join("user");
                std::fs::create_dir_all(&unit_dir)?;
                let unit_path = unit_dir.join("tetherd.service");
                let unit = format!(
                    "[Unit]\n\
                     Description=Tether local context engine daemon\n\
                     After=default.target\n\
                     \n\
                     [Service]\n\
                     Type=simple\n\
                     ExecStart={}\n\
                     Restart=on-failure\n\
                     RestartSec=2\n\
                     StandardOutput=journal\n\
                     StandardError=journal\n\
                     \n\
                     [Install]\n\
                     WantedBy=default.target\n",
                    exe.display()
                );
                std::fs::write(&unit_path, unit)?;
                writeln!(stdout, "installed {}", unit_path.display())?;
                writeln!(
                    stdout,
                    "run: systemctl --user daemon-reload && systemctl --user enable --now tetherd.service"
                )?;
            }
        },
        Commands::Mcp => {
            // Drop stdout lock before handing stdio over to the MCP JSON-RPC transport.
            drop(stdout);
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(TetherMcpServer::new(client).serve_stdio())?;
            return Ok(());
        }
    }
    stdout.flush()?;
    Ok(())
}

fn init_stderr_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}
