use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use nar_hill_climb::adapters::config::{ConfigError, InvalidRepository, ResolveSettingsError};
use nar_hill_climb::adapters::jj::{
    JjError, JjVersionError, LandWinnerError, ResolveBookmarkError,
};
use nar_hill_climb::adapters::store::{ListClimbsError, ReadClimbError, StoreWriteError};
use nar_hill_climb::adapters::t3::client::ProtocolFailure;
use nar_hill_climb::adapters::t3::oauth::{
    CallbackPage, DiscoveryFailure, InvalidCallback, InvalidUrl, ListenerFailure, LoginNotice,
    RefreshFailure, SaveCredentialsError, TokenFailure,
};
use nar_hill_climb::adapters::t3::{AuthError, CredentialError, LoginError, T3Error};
use nar_hill_climb::app::config_inspection::InspectConfigError;
use nar_hill_climb::app::doctor::DoctorFailedError;
use nar_hill_climb::app::orchestrator::{
    CancelClimbError, OpenClimbError, ReportComparisonError, ReportStepDoneError, StartClimbError,
};
use nar_hill_climb::app::watchdog::BackgroundTaskError;
use nar_hill_climb::diagnostics::{DoctorConclusion, Finding, Warning};
use nar_hill_climb::entrypoints::cli::CliError;
use nar_hill_climb::entrypoints::history::UnknownRound;
use nar_hill_climb::entrypoints::mcp::{
    ClimbIdParams, EncodeResponseError, McpServeError, ReportComparisonParams,
    ReportStepDoneParams, StartClimbParams, ToMcpError,
};
use nar_hill_climb::infra::fs::AtomicWriteError;
use nar_hill_climb::infra::paths::NoDirectoriesError;
use nar_hill_climb_core::{
    AlreadyFinishedError, CommitTreeError, ComparisonMismatch, ComparisonReportError, ModelId,
    SettingsError, StepLookupError,
};
use rmcp::handler::server::tool::parse_json_object;
use rmcp::object;
use strum::VariantArray;

use crate::document::{Report, blockquote, heading};
use crate::main_helpers::{bookmark, climb_id, commit_id, step_token};

pub fn render(registered_tools: &BTreeSet<String>) -> Report<String> {
    let mut by_error = ToolErrors::default();

    by_error.record::<StartClimbError>("start_climb");
    by_error.record::<InspectConfigError>("climb_config");
    by_error.record::<ListClimbsError>("list_climbs");
    by_error.record::<ReadClimbError>("climb_status");
    by_error.record::<UnknownRound>("climb_status");
    by_error.record::<CancelClimbError>("cancel_climb");
    by_error.record::<ReportStepDoneError>("report_step_done");
    by_error.record::<ReportComparisonError>("report_comparison");

    let covered = by_error.tools;
    if &covered != registered_tools {
        return Err(format!(
            "ERRORS tool list mismatch: documented {covered:?}, registered {registered_tools:?}"
        )
        .into());
    }

    let mut out = heading("Errors and diagnostics");
    out.push_str(
        "Braces mark values supplied at runtime. Each tool entry lists the tools whose return types allow that error. The MCP framework can also reject invalid input before calling a tool.\n",
    );

    for (name, messages) in by_error.messages {
        writeln!(out, "\n## {name}")?;
        for (text, tools) in messages {
            writeln!(out, "\n{}\n", tools.join(", "))?;
            blockquote(&mut out, &text);
        }
    }

    let encode_err = EncodeResponseError {
        detail: "{detail}".to_owned(),
    };
    writeln!(out, "\n## EncodeResponse\n\nAll tools\n")?;
    blockquote(&mut out, &encode_err.to_mcp_error().message);

    write_input_errors(&mut out);
    write_diagnostics(&mut out)?;
    Ok(out)
}

fn write_input_errors(out: &mut String) {
    out.push_str("\n## Examples of rejected MCP arguments\n");
    let errors = [
        parse_json_object::<ClimbIdParams>(object!({"climb_id": ""})).err(),
        parse_json_object::<ReportStepDoneParams>(object!({"climb_id":"id","step_token":""})).err(),
        parse_json_object::<ReportComparisonParams>(
            object!({"climb_id":"id","step_token":"token","winner":"A","gap":""}),
        )
        .err(),
        parse_json_object::<StartClimbParams>(object!({"repo_path":"repo","bookmark":""})).err(),
        parse_json_object::<StartClimbParams>(object!({"repo_path":"repo","origin_thread_id":""}))
            .err(),
        parse_json_object::<StartClimbParams>(
            object!({"repo_path":"repo","models":[{"model":"model","providerInstanceId":""}]}),
        )
        .err(),
    ];
    for error in errors.into_iter().flatten() {
        out.push('\n');
        blockquote(out, &error.message);
    }
}

fn write_diagnostics(out: &mut String) -> Report<()> {
    out.push_str("\n## Doctor\n");
    for (_, finding) in Finding::catalog() {
        out.push('\n');
        blockquote(out, &finding.line());
    }

    for (_, conclusion) in DoctorConclusion::catalog() {
        out.push('\n');
        blockquote(out, &conclusion.to_string());
    }

    out.push_str("\n## Operational warnings\n");
    for (_, warning) in Warning::catalog() {
        out.push('\n');
        blockquote(out, &warning.line());
    }

    out.push_str("\n## Login instructions and warnings\n");
    for (_, notice) in LoginNotice::catalog() {
        out.push('\n');
        blockquote(out, notice.to_string().trim());
    }
    out.push_str("\n## Login callback pages\n");
    for (_, page) in CallbackPage::catalog() {
        writeln!(out, "\n```html\n{page}\n```")?;
    }

    out.push_str("\n## Command line and server startup\n");
    for (name, messages) in cli_and_startup_errors() {
        writeln!(out, "\n### {name}")?;
        for text in messages {
            out.push('\n');
            blockquote(out, &text);
        }
    }

    Ok(())
}

#[derive(Default)]
struct ToolErrors {
    tools: BTreeSet<String>,
    messages: BTreeMap<String, BTreeMap<String, Vec<&'static str>>>,
}

impl ToolErrors {
    fn record<E: Examples + ToMcpError>(&mut self, tool: &'static str) {
        self.tools.insert(tool.to_owned());
        for (name, err) in E::examples() {
            let message = err.to_mcp_error().message.into_owned();
            let tools = self
                .messages
                .entry(name)
                .or_default()
                .entry(message)
                .or_default();
            if !tools.contains(&tool) {
                tools.push(tool);
            }
        }
    }
}

fn cli_and_startup_errors() -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, err) in CliError::examples() {
        out.entry(name).or_default().insert(err.line());
    }
    for (name, err) in JjVersionError::examples() {
        out.entry(name).or_default().insert(err.to_string());
    }
    out
}

trait Examples: Sized {
    fn examples() -> Vec<(String, Self)>;
}

fn wrap<E: Examples, T>(constructor: fn(E) -> T) -> impl Iterator<Item = (String, T)> {
    E::examples()
        .into_iter()
        .map(move |(name, err)| (name, constructor(err)))
}

// Each constructor also supplies its pattern for the exhaustiveness check.
// Forwarding variants inherit every example of the error they wrap.
macro_rules! examples {
    ($error:ident {
        $($variant:ident $(($value:expr))? $({$($fields:tt)*})?
            $(for $pattern:pat in $source:expr)? => $label:expr;)*
        $(.. $wrapper:ident;)*
    }) => {
        const _: fn(&$error) = |err| match err {
            $($error::$variant { .. } => (),)*
            $($error::$wrapper(_) => (),)*
        };

        impl Examples for $error {
            fn examples() -> Vec<(String, Self)> {
                let mut items = Vec::new();
                $(
                    $(for $pattern in $source)? {
                        items.push((String::from($label), Self::$variant $(($value))? $({$($fields)*})?));
                    }
                )*
                $(items.extend(wrap(Self::$wrapper));)*
                items
            }
        }
    };
}

fn empty_identifier() -> nar_hill_climb_core::InvalidIdentifier {
    nar_hill_climb_core::InvalidIdentifier::Empty { field: "{field}" }
}

fn io_err() -> std::io::Error {
    std::io::Error::other("{io_error}")
}

examples! { ConfigError {
    Read { path: "{path}".into(), detail: "{detail}".into() } => "Config.Read";
    Parse { path: "{path}".into(), detail: "{detail}".into() } => "Config.Parse";
}}

examples! { SettingsError {
    ZeroConcurrency => "Settings.ZeroConcurrency";
    InvalidUnitInterval { value: 1.5 } => "Settings.InvalidUnitInterval";
    DuplicateName { name: ModelId::from_seed(0) } => "Settings.DuplicateName";
    UnknownModel { round: 2, role: "comparers", name: ModelId::from_seed(0), available: "opus, gpt".into() } => "Settings.UnknownModel";
    EmptyRole { round: 1, role: "climbers" } => "Settings.EmptyRole";
    EmptyRotation => "Settings.EmptyRotation";
    NoModels => "Settings.NoModels";
    NoPrinciples => "Settings.NoPrinciples";
}}

examples! { ResolveSettingsError {
    Principle { path: "{path}".into(), detail: "{detail}".into() } => "Principle";
    Target { path: "{path}".into() } => "Target";
    MissingSetting { field: "`principles` and `models`", path: "{path}".into() } => "MissingSetting";
    .. Config;
    .. Settings;
}}

examples! { CommitTreeError {
    DuplicateCommit { commit: commit_id(0x2000_0001) } => "CommitTree.DuplicateCommit";
    UnknownCommitParent { commit: commit_id(0x2000_0001), parent: commit_id(0x1000_0001) }
        => "CommitTree.UnknownCommitParent";
    CommitCycle { commit: commit_id(0x2000_0001) } => "CommitTree.CommitCycle";
    RootInCommitTree { root: commit_id(0x1000_0001) } => "CommitTree.RootInCommitTree";
}}

examples! { JjError {
    Revision { revision: "{revision}".into(), count: 2 } => "Jj.Revision";
    BookmarkInUse { bookmark: bookmark(0x1111_2222) } => "Jj.BookmarkInUse";
    InvalidBookmark { bookmark: "{bookmark}".parse().unwrap_or_else(|_| bookmark(0x1111_2222)) } => "Jj.InvalidBookmark";
    Spawn { bin: "{bin}".into(), cwd: "{cwd}".into(), detail: "{detail}".into() } => "Jj.Spawn";
    Command {
        bin: "{bin}".into(), args: "{args}".into(), status: "{status}".into(), output: "{output}".into(),
    } => "Jj.Command";
    EmptyOutput(empty_identifier()) => "Jj.EmptyOutput";
    Io(io_err()) => "Jj.Io";
}}

examples! { JjVersionError {
    Spawn { bin: "{bin}".into(), detail: "{detail}".into() } => "JjVersion.Spawn";
    Failed { bin: "{bin}".into(), status: "{status}".into(), stderr: "{stderr}".into() }
        => "JjVersion.Failed";
}}

examples! { LandWinnerError {
    MissingWinner { winning_commit: commit_id(0x2000_0001) } => "Jj.MissingWinner";
    MissingRebase { winning_commit: commit_id(0x2000_0001), starting_commit: commit_id(0x1000_0001) }
        => "Jj.MissingRebase";
    .. Jj;
}}

examples! { ResolveBookmarkError {
    MissingBookmark { bookmark: bookmark(0x1111_2222) } => "Jj.MissingBookmark";
    .. Jj;
}}

examples! { CredentialError {
    Read { path: "{path}".into(), detail: "{detail}".into() } => "Credentials.Read";
    Parse { path: "{path}".into(), detail: "{detail}".into() } => "Credentials.Parse";
}}

examples! { SaveCredentialsError {
    Encode { detail: "{error}".into() } => "Encode";
    .. Write;
}}

examples! { AuthError {
    NotLoggedIn => "Auth.NotLoggedIn";
    MissingRefreshToken => "Auth.MissingRefreshToken";
    RefusedLogin { status: "{status}".into() } => "Auth.RefusedLogin";
    RefreshFailed { detail } for (name, detail) in RefreshFailure::catalog()
        => format!("Auth.RefreshFailed.{name}");
    SaveCredentials { detail } for (name, detail) in SaveCredentialsError::examples()
        => format!("Auth.SaveCredentials.{name}");
}}

examples! { T3Error {
    Unreachable { endpoint: "{endpoint}".into(), detail: "{detail}".into() } => "T3.Unreachable";
    Rejected { tool: "{tool}".into(), detail: "{detail}".into() } => "T3.Rejected";
    Protocol { operation: "{operation}".into(), detail } for (name, detail) in ProtocolFailure::catalog()
        => format!("T3.Protocol.{name}");
    .. Auth;
    .. Credentials;
}}

examples! { AtomicWriteError {
    NoParent { path: "{path}".into() } => "Write.NoParent";
    Rename { detail: "{detail}".into() } => "Write.Rename";
    Io(io_err()) => "Write.Io";
}}

examples! { StoreWriteError {
    WrongLock { climb: climb_id(0x1111_0001), locked: climb_id(0x1111_0002) } => "Store.WrongLock";
    EncodeState { detail: "{detail}".into() } => "Store.EncodeState";
    Lock { path: "{path}".into(), detail: "{detail}".into() } => "Store.Lock";
    Io(io_err()) => "Io";
    Write(err) for (name, err) in AtomicWriteError::examples() => format!("Store.{name}");
}}

examples! { ListClimbsError {
    DecodeState { path: "{path}".into(), detail: "{detail}".into() } => "Store.DecodeState";
    Io(io_err()) => "Io";
}}

impl Examples for UnknownRound {
    fn examples() -> Vec<(String, Self)> {
        vec![(
            "UnknownRound".into(),
            Self {
                requested: 4,
                latest: 2,
            },
        )]
    }
}

examples! { ReadClimbError {
    ClimbNotFound { climb_id: climb_id(0x1111_2222) } => "ClimbNotFound";
    DecodeState { path: "{path}".into(), detail: "{detail}".into() } => "Store.DecodeState";
    Io(io_err()) => "Io";
}}

examples! { InspectConfigError {
    Repository(InvalidRepository("{repo_path}".into())) => "Repository";
    .. Config;
    .. Settings;
    .. Credentials;
}}

examples! { StartClimbError {
    Repository(InvalidRepository("{repo_path}".into())) => "Repository";
    Launch { detail: "{detail}".into() } => "Launch";
    .. ResolveSettings;
    .. Jj;
    .. T3;
    .. StoreWrite;
}}

examples! { OpenClimbError {
    AlreadyFinished(AlreadyFinishedError) => "AlreadyFinished";
    .. Lock;
    .. ReadClimb;
    .. Config;
    .. T3;
}}

examples! { CancelClimbError {
    .. Open;
    .. StoreWrite;
}}

fn token() -> nar_hill_climb_core::StepToken {
    step_token(0xaaaa_bbbb_cccc_dddd_1111_2222_3333_4444)
}

examples! { StepLookupError {
    AlreadyFinished(AlreadyFinishedError) => "AlreadyFinished";
    UnknownStepToken { token: token() } => "UnknownStepToken";
}}

examples! { ComparisonReportError {
    WrongStepKind { token: token(), mismatch } for &mismatch in ComparisonMismatch::VARIANTS
        => format!("WrongStepKind.{mismatch:?}");
    .. Step;
}}

examples! { ReportStepDoneError {
    WrongCallback { token: token() } => "WrongCallback";
    .. Open;
    .. Step;
    .. CommitTree;
    .. Jj;
    .. ResolveBookmark;
    .. StoreWrite;
}}

examples! { ReportComparisonError {
    .. Open;
    .. Report;
    .. StoreWrite;
}}

examples! { BackgroundTaskError {
    .. Read;
    .. Write;
    .. T3;
}}

examples! { LoginError {
    Unreachable { origin: "{origin}".into(), detail: "{error}".into() } => "Login.Unreachable";
    Timeout => "Login.Timeout";
    Denied { error: "{error}".into() } => "Login.Denied";
    InvalidUrl { url: "{url}".into(), reason } for (name, reason) in InvalidUrl::catalog()
        => format!("Login.InvalidUrl.{name}");
    Discovery { url: "{url}".into(), detail } for (name, detail) in DiscoveryFailure::catalog()
        => format!("Login.Discovery.{name}");
    CallbackListener { detail } for (name, detail) in ListenerFailure::catalog()
        => format!("Login.CallbackListener.{name}");
    InvalidCallback { detail } for (name, detail) in InvalidCallback::catalog()
        => format!("Login.InvalidCallback.{name}");
    TokenExchange { detail } for (name, detail) in TokenFailure::catalog()
        => format!("Login.TokenExchange.{name}");
    SaveCredentials { detail } for (name, detail) in SaveCredentialsError::examples()
        => format!("Login.SaveCredentials.{name}");
}}

examples! { McpServeError {
    Start { detail: "{detail}".into() } => "Serve.Start";
    Terminated { detail: "{detail}".into() } => "Serve.Terminated";
}}

examples! { CliError {
    Doctor(DoctorFailedError) => "DoctorFailed";
    NoDirectories(NoDirectoriesError) => "NoDirectories";
    InvalidIdentifier(empty_identifier()) => "InvalidIdentifier";
    ConfigAlreadyExists { path: "{path}".into() } => "ConfigAlreadyExists";
    EncodeJson { detail: "{detail}".into() } => "EncodeJson";
    Io(io_err()) => "Io";
    .. List;
    .. Status;
    .. Round;
    .. Cancel;
    .. Login;
    .. Background;
    .. Serve;
}}
