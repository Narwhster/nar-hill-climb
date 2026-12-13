use clap::{CommandFactory, Parser, Subcommand};
use nar_hill_climb_core::{ClimbId, EnvironmentId, InvalidIdentifier, ThreadId};
use std::io::IsTerminal as _;
use std::path::PathBuf;
use std::process::ExitCode;

use super::history::{ListClimbsOutput, RoundDetail, StatusText, UnknownRound};
use super::mcp::{self, McpServeError};
use crate::adapters::config::{DEFAULT_T3_MCP_URL, STARTER_CONFIG_TOML};
use crate::adapters::store::{ListClimbsError, ReadClimbError};
use crate::adapters::t3::{LoginError, run_browser_login};
use crate::app::doctor::{self, DoctorFailedError};
use crate::app::orchestrator::{CancelClimbError, OpenClimbError, Orchestrator};
use crate::app::watchdog::{self, BackgroundTaskError};
use crate::infra::paths::{AppPaths, NoDirectoriesError};

#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error(transparent)]
    NoDirectories(#[from] NoDirectoriesError),
    #[error(transparent)]
    InvalidIdentifier(#[from] InvalidIdentifier),
    #[error(transparent)]
    Serve(#[from] McpServeError),
    #[error(transparent)]
    Doctor(#[from] DoctorFailedError),
    #[error(
        "A config already exists at `{path}`. Edit it there or use `init --force` to replace it."
    )]
    ConfigAlreadyExists { path: PathBuf },
    #[error(transparent)]
    Login(#[from] LoginError),
    #[error(transparent)]
    List(#[from] ListClimbsError),
    #[error(transparent)]
    Status(#[from] ReadClimbError),
    #[error(transparent)]
    Round(#[from] UnknownRound),
    #[error(transparent)]
    Cancel(#[from] CancelClimbError),
    #[error(transparent)]
    Background(#[from] BackgroundTaskError),
    #[error("Could not format the result as JSON. {detail}")]
    EncodeJson { detail: String },
    #[error("Could not write the starter config. {0}")]
    Io(#[from] std::io::Error),
}

impl CliError {
    #[must_use]
    pub fn line(&self) -> String {
        let hint = match self {
            Self::Status(ReadClimbError::ClimbNotFound { .. })
            | Self::Cancel(CancelClimbError::Open(OpenClimbError::ReadClimb(
                ReadClimbError::ClimbNotFound { .. },
            ))) => ". Run `nar-hill-climb list` to find the climb ID.",
            Self::Cancel(CancelClimbError::Open(OpenClimbError::AlreadyFinished(_))) => {
                ". Run `nar-hill-climb status <climb-id>` to see the result."
            }
            _ => "",
        };
        format!("error: {self}{hint}")
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "nar-hill-climb",
    version,
    about = "Improve a repository with T3 Code agents and your own principles",
    long_about = "Improve a repository with T3 Code agents and your own principles. Climbers propose changes.\nComparers judge each one blind against its parent. Review the result on a new jj bookmark.",
    after_help = "First climb
  1. Add nar-hill-climb as a stdio MCP server for the whole T3 Code environment.
     Use `nar-hill-climb` as the command with no arguments.
  2. Run `nar-hill-climb login` and choose Full access in the browser.
  3. Ask a T3 Code agent to run a hill climb with your models and principles.

Use `nar-hill-climb init` to save defaults and `nar-hill-climb doctor` to check setup."
)]
struct Cli {
    #[arg(
        help = "Override global config.toml path",
        long,
        env = "NAR_HILL_CLIMB_CONFIG",
        hide_env_values = true,
        global = true
    )]
    config: Option<PathBuf>,

    #[arg(
        help = "Override state directory path",
        long,
        env = "NAR_HILL_CLIMB_STATE_DIR",
        hide_env_values = true,
        global = true
    )]
    state_dir: Option<PathBuf>,

    #[arg(
        help = "Inherited T3 Code thread id (populated automatically inside T3 Code agent sessions)",
        long,
        env = "T3CODE_THREAD_ID",
        hide = true,
        global = true
    )]
    origin_thread_id: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(about = "Run the MCP server over stdio")]
    Serve,
    #[command(
        about = "Log in to T3 Code in your browser so climbs can start and manage threads",
        long_about = "Log in to T3 Code in your browser so climbs can start and manage threads.\n\n\
Get a sign-in code from T3 Code → Settings → Sharing & access or run `t3 auth pairing create`. \
Choose Full access so workers can edit files and run commands without waiting for approval."
    )]
    Login {
        #[arg(
            help = "T3 Code MCP endpoint (default http://127.0.0.1:3773/mcp)",
            long
        )]
        url: Option<String>,
        #[arg(
            help = "Print the authorization URL instead of launching the system browser",
            long
        )]
        no_browser: bool,
    },
    #[command(about = "Create a global config with examples of saved defaults")]
    Init {
        #[arg(help = "Overwrite an existing config.toml", long)]
        force: bool,
    },
    #[command(about = "Check jj, T3 Code login, server registration and saved defaults")]
    Doctor {
        #[arg(
            help = "Check project defaults and principles at this repository root",
            long
        )]
        repo: Option<PathBuf>,
    },
    #[command(about = "List active and finished climbs, most recent first")]
    List {
        #[arg(help = "Show climbs in this repository", long)]
        repo: Option<PathBuf>,
        #[arg(help = "Print JSON", long)]
        json: bool,
    },
    #[command(about = "Show a climb's progress, changes and verdicts")]
    Status {
        #[arg(help = "ID from `nar-hill-climb list`")]
        climb_id: ClimbId,
        #[arg(help = "Show votes and thread links for one round", long)]
        round: Option<usize>,
        #[arg(help = "Print the full record or the selected round as JSON", long)]
        json: bool,
    },
    #[command(about = "Stop a climb and keep the results of completed rounds")]
    Cancel {
        #[arg(help = "Climb identifier to cancel")]
        climb_id: ClimbId,
    },
    #[command(
        about = "Internal sliding-window inactivity watchdog for one active climb",
        hide = true
    )]
    Watchdog {
        #[arg(help = "Climb identifier to watch")]
        climb_id: ClimbId,
    },
    #[command(
        about = "Internal deferred archiver for completed child threads",
        hide = true
    )]
    ArchiveThreads {
        #[arg(help = "Optional T3 Code environment id", long)]
        environment_id: Option<EnvironmentId>,
        #[arg(help = "Thread ids to archive once their turn completes")]
        thread_ids: Vec<ThreadId>,
    },
}

#[must_use]
pub fn help_text() -> String {
    Cli::command().render_long_help().to_string()
}

pub async fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.command.is_none() && std::io::stdin().is_terminal() {
        print!("{}", help_text());
        return ExitCode::SUCCESS;
    }
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{}", err.line());
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<(), CliError> {
    let paths = AppPaths::resolve(cli.config.clone(), cli.state_dir.clone())?;
    let origin_thread = match cli.origin_thread_id {
        Some(raw) if !raw.trim().is_empty() => Some(ThreadId::parse(raw)?),
        _ => None,
    };

    match cli.command.unwrap_or(Command::Serve) {
        Command::Serve => {
            let orchestrator = Orchestrator::new(paths, cli.state_dir, origin_thread);
            mcp::serve_stdio(orchestrator).await?;
            Ok(())
        }
        Command::Login { url, no_browser } => run_login(&paths, url, no_browser).await,
        Command::Init { force } => run_init(&paths, force),
        Command::Doctor { repo } => Ok(doctor::run(&paths, repo.as_deref()).await?),
        Command::List { json, repo } => {
            let orchestrator = Orchestrator::new(paths, cli.state_dir, origin_thread);
            let summaries = orchestrator.list()?;
            let list = ListClimbsOutput::new(&summaries, repo.as_deref());
            if json {
                print_json(&list.climbs)?;
            } else {
                print!("{list}");
            }
            Ok(())
        }
        Command::Status {
            climb_id,
            round,
            json,
        } => {
            let orchestrator = Orchestrator::new(paths, cli.state_dir, origin_thread);
            let summary = orchestrator.status(&climb_id)?;
            if let Some(number) = round {
                let detail = RoundDetail::new(&summary, number)?;
                if json {
                    print_json(&detail)?;
                } else {
                    print!("{detail}");
                }
            } else if json {
                print_json(&summary)?;
            } else {
                print!("{}", StatusText(&summary));
            }
            Ok(())
        }
        Command::Cancel { climb_id } => {
            let orchestrator = Orchestrator::new(paths, cli.state_dir, origin_thread);
            let result = orchestrator.cancel(&climb_id).await?;
            println!(
                "Canceled {} during round {}.",
                result.climb_id, result.round
            );
            if let Some(bookmark) = result.bookmark {
                let kept = result.kept;
                let change = if kept == 1 { "change" } else { "changes" };
                println!("Kept {kept} {change} on {bookmark}.");
            }
            Ok(())
        }
        Command::Watchdog { climb_id } => {
            watchdog::run_watchdog(paths, climb_id).await?;
            Ok(())
        }
        Command::ArchiveThreads {
            environment_id,
            thread_ids,
        } => {
            watchdog::run_deferred_archive(paths, environment_id, thread_ids).await?;
            Ok(())
        }
    }
}

fn print_json(value: &impl serde::Serialize) -> Result<(), CliError> {
    let json = serde_json::to_string_pretty(value).map_err(|err| CliError::EncodeJson {
        detail: err.to_string(),
    })?;
    println!("{json}");
    Ok(())
}

async fn run_login(
    paths: &AppPaths,
    url: Option<String>,
    no_browser: bool,
) -> Result<(), CliError> {
    paths.ensure_dirs()?;
    let mcp_url = url.as_deref().unwrap_or(DEFAULT_T3_MCP_URL);
    let creds = run_browser_login(mcp_url, &paths.oauth_file, !no_browser).await?;
    println!("Connected to T3 Code at {}.", creds.mcp_url);
    println!("Run `nar-hill-climb doctor` to check your setup.");
    Ok(())
}

fn run_init(paths: &AppPaths, force: bool) -> Result<(), CliError> {
    if paths.config_file.exists() && !force {
        return Err(CliError::ConfigAlreadyExists {
            path: paths.config_file.clone(),
        });
    }
    if let Some(parent) = paths.config_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&paths.config_file, STARTER_CONFIG_TOML)?;
    println!("Wrote {}", paths.config_file.display());
    println!(
        "Edit this file for global defaults. For one project, put [defaults] in .nar-hill-climb.toml at the repository root."
    );
    println!("Run `nar-hill-climb doctor --repo .` from the repository root to check the result.");
    Ok(())
}
