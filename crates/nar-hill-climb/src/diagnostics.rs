use std::error::Error;
use std::fmt::Display;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Ok,
    Warn,
    Fail,
}

impl Level {
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Info => "[info]",
            Self::Ok => "[ok]  ",
            Self::Warn => "[warn]",
            Self::Fail => "[fail]",
        }
    }
}

// Each constructor takes only the substitutions for its own message.
// The same format string renders both a live diagnostic and its catalog entry.
macro_rules! diagnostics {
    ($name:ident $(: $level:ty)? {
        $($method:ident($($arg:ident: $ty:ty),*) => $($severity:path,)? $text:literal;)*
    }) => {
        #[derive(Debug)]
        pub struct $name {
            text: String,
            $(level: $level,)?
        }

        impl $name {
            $(
                pub(crate) fn $method($($arg: $ty),*) -> Self {
                    Self { text: format_args!($text).to_string(), $(level: $severity,)? }
                }
            )*

            pub fn catalog() -> impl Iterator<Item = (&'static str, Self)> {
                [$(
                    (stringify!($method), Self {
                        text: format_args!(
                            $text,
                            $($arg = concat!("{", stringify!($arg), "}")),*
                        ).to_string(),
                        $(level: $severity,)?
                    })
                ),*].into_iter()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.text)
            }
        }
    };
}
pub(crate) use diagnostics;

diagnostics! { Warning {
    forget_workspace(workspace: impl Display, error: impl Error) => "failed to forget jj workspace `{workspace}`: {error}";
    forget_export(workspace: impl Display, error: impl Error) => "failed to forget temporary export workspace `{workspace}`: {error}";
    unlock(error: impl Error) => "failed to unlock climb lock file: {error}";
    initialize(error: impl Error) => "failed sending notifications/initialized to T3 MCP: {error}";
    watchdog(climb_id: impl Display, error: impl Error) => "failed to spawn inactivity watchdog for `{climb_id}`: {error}";
    clean_workspace(workspace: impl Display, error: impl Error) => "failed to clean workspace `{workspace}`: {error}";
    abandon(error: impl Error) => "Could not remove discarded commits. {error}";
    archiver(error: impl Error) => "failed to spawn deferred thread archiver: {error}";
    interrupt(thread_id: impl Display, error: impl Error) => "failed to interrupt thread `{thread_id}`: {error}";
    archive(thread_id: impl Display, error: impl Error) => "failed to archive thread `{thread_id}`: {error}";
    archive_finished(thread_id: impl Display, error: impl Error) => "failed to archive finished thread `{thread_id}`: {error}";
    notify(thread_id: impl Display, error: impl Error) => "failed to send summary to origin thread `{thread_id}`: {error}";
    remove_dir(path: impl Display, error: impl Error) => "failed to remove temporary dir `{path}`: {error}";
    not_found_page(path: &str, error: impl Error) => "failed writing 404 response for `{path}`: {error}";
    denial_page(error: impl Error) => "failed writing OAuth error page: {error}";
    mismatch_page(error: impl Error) => "failed writing OAuth mismatch page: {error}";
    success_page(error: impl Error) => "failed writing OAuth success page: {error}";
}}

impl Warning {
    pub(crate) fn emit(&self) {
        eprintln!("{}", self.line());
    }

    #[must_use]
    pub fn line(&self) -> String {
        format!("warning: {self}")
    }
}

diagnostics! { DoctorConclusion {
    ready() => "Ready. Ask a T3 Code agent to run a hill climb.";
    warnings() => "Check the warnings before starting a climb.";
}}

diagnostics! { Finding: Level {
    global_config(path: impl Display) => Level::Ok, "Global defaults at {path}";
    no_global_config() => Level::Info, "Run `nar-hill-climb init` if you want to save global defaults.";
    repo_config(path: impl Display) => Level::Ok, "Project defaults at {path}";
    invalid_repository(path: impl Display) => Level::Fail, "Use `--repo` with a Git or jj repository root. Got `{path}`.";
    invalid_config(error: impl Error) => Level::Fail, "{error}";
    principle(path: impl Display) => Level::Ok, "Principles at {path}";
    no_principles() => Level::Info, "Include a principles file in your request.";
    limits(rounds: String, threshold: String, concurrency: impl Display) => Level::Info, "Limits    {rounds} · minimum pass rate {threshold} · concurrency {concurrency}";
    round(index: usize, climbers: String, comparers: String) => Level::Ok, "Round {index}   Climbers  {climbers}    Comparers  {comparers}";
    no_models() => Level::Info, "Choose models in your request. Your T3 Code agent can list the available models.";
    invalid_defaults(error: impl Error) => Level::Fail, "{error}";
    bad_principle(error: impl Error) => Level::Fail, "{error}";
    relative_path(path: impl Display) => Level::Warn, "Run `nar-hill-climb doctor --repo <path>` to check `{path}` in a repository.";
    jj_available(version: String) => Level::Ok, "{version}";
    jj_failed(error: impl Error) => Level::Fail, "{error}";
    not_logged_in() => Level::Fail, "Run `nar-hill-climb login` and approve access to T3 Code in your browser.";
    invalid_credentials(error: impl Error) => Level::Fail, "{error}";
    server_registered() => Level::Ok, "nar-hill-climb is enabled for the whole T3 Code environment.";
    missing_server() => Level::Warn, "Register a stdio MCP server for the whole T3 Code environment so workers can report back. Use `nar-hill-climb` as the command with no arguments.";
    missing_provider(provider: impl Display) => Level::Fail, "T3 Code has no provider `{provider}`. Ask your agent for provider IDs with `orchestrator_capabilities`.";
    unknown_model(model: impl Display, provider: impl Display) => Level::Warn, "T3 Code doesn't list `{model}` for `{provider}`. Check the model ID before starting a climb.";
    reachable(url: &str) => Level::Ok, "Connected to T3 Code at {url}";
    check_failed(error: impl Error) => Level::Fail, "{error}";
}}

impl Finding {
    #[must_use]
    pub const fn level(&self) -> Level {
        self.level
    }

    #[must_use]
    pub fn line(&self) -> String {
        format!("{} {self}", self.level.tag())
    }
}
