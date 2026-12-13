use nar_hill_climb_core::{
    BookmarkName, ClimbId, CommitId, ComparisonReportError, Gap, Lens, StepToken, ThreadId,
};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{ServerCapabilities, ServerConfig};
use rmcp::{ErrorData, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use super::history::{ClimbOverview, ListClimbsOutput, RoundDetail, UnknownRound};

use crate::adapters::config::PartialClimbConfig;
use crate::adapters::jj::JjError;
use crate::adapters::store::{ListClimbsError, ReadClimbError};
use crate::adapters::t3::{AuthError, CredentialError, T3Error};
use crate::app::config_inspection::InspectConfigError;
use crate::app::orchestrator::{
    CancelClimbError, OpenClimbError, Orchestrator, ReportComparisonError, ReportStepDoneError,
    StartClimbError, StartClimbInput, StartClimbOutput,
};

pub const SERVER_INSTRUCTIONS: &str = "\
A hill climb improves a repository according to the user's principles. Climbers propose changes. \
Other agents compare each change blind against its parent. The next round builds on the changes worth keeping.";

pub const STEP_RECORDED: &str = "Step complete.";
pub const VERDICT_RECORDED: &str = "Verdict recorded.";

#[derive(Debug, thiserror::Error)]
#[error("failed to encode response: {detail}")]
pub struct EncodeResponseError {
    pub detail: String,
}

impl EncodeResponseError {
    #[must_use]
    pub fn to_mcp_error(&self) -> ErrorData {
        ErrorData::internal_error(self.to_string(), None)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum McpServeError {
    #[error("MCP stdio server failed to start: {detail}")]
    Start { detail: String },
    #[error("MCP stdio server terminated with error: {detail}")]
    Terminated { detail: String },
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartClimbParams {
    /// Absolute path to the Git or jj repository root.
    pub repo_path: String,
    /// Focus on this directory relative to the repository root.
    pub target_path: Option<String>,
    /// A single jj revision. Defaults to the working copy.
    pub start_from: Option<String>,
    #[serde(flatten)]
    pub overrides: PartialClimbConfig,
    /// New bookmark for the result. Defaults to `hill-climb/<id>`.
    #[schemars(with = "Option<String>")]
    pub bookmark: Option<BookmarkName>,
    /// Where to send the result. Defaults to the calling thread.
    #[schemars(with = "Option<String>")]
    pub origin_thread_id: Option<ThreadId>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportStepDoneParams {
    #[schemars(with = "String")]
    pub climb_id: ClimbId,
    #[schemars(with = "String")]
    pub step_token: StepToken,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportComparisonParams {
    #[schemars(with = "String")]
    pub climb_id: ClimbId,
    #[schemars(with = "String")]
    pub step_token: StepToken,
    pub winner: Lens,
    pub gap: Gap,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClimbIdParams {
    #[schemars(with = "String")]
    pub climb_id: ClimbId,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepoParams {
    /// Absolute path to the repository root.
    pub repo_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusParams {
    #[schemars(with = "String")]
    pub climb_id: ClimbId,
    /// A round number for individual verdicts and archived threads.
    #[schemars(range(min = 1))]
    pub round: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StartClimbToolOutput {
    pub climb_id: ClimbId,
    pub bookmark: BookmarkName,
    pub starting_commit: CommitId,
    pub launched_climbers: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queued_climbers: Option<core::num::NonZeroUsize>,
    pub next: &'static str,
}

impl From<StartClimbOutput> for StartClimbToolOutput {
    fn from(out: StartClimbOutput) -> Self {
        Self {
            climb_id: out.climb_id,
            bookmark: out.bookmark,
            starting_commit: out.starting_commit,
            launched_climbers: out.launched_climbers,
            queued_climbers: out.queued_climbers,
            next: if out.will_notify {
                "Tell the user the climb has started. We’ll send the result to the originating thread, so you don’t need to poll."
            } else {
                "No thread is attached. Use `climb_status` with this climb ID to get the result."
            },
        }
    }
}

pub trait ToMcpError {
    fn to_mcp_error(&self) -> ErrorData;
}

impl ToMcpError for AuthError {
    fn to_mcp_error(&self) -> ErrorData {
        match self {
            Self::SaveCredentials { .. } | Self::RefreshFailed { .. } => {
                ErrorData::internal_error(self.to_string(), None)
            }
            _ => ErrorData::invalid_params(self.to_string(), None),
        }
    }
}

impl ToMcpError for CredentialError {
    fn to_mcp_error(&self) -> ErrorData {
        ErrorData::internal_error(self.to_string(), None)
    }
}

impl ToMcpError for T3Error {
    fn to_mcp_error(&self) -> ErrorData {
        match self {
            Self::Auth(err) => err.to_mcp_error(),
            Self::Credentials(err) => err.to_mcp_error(),
            Self::Rejected { .. } => ErrorData::invalid_params(self.to_string(), None),
            Self::Unreachable { .. } => ErrorData::internal_error(
                format!(
                    "{self}. Check that T3 Code is running. Run `nar-hill-climb doctor` to check the connection."
                ),
                None,
            ),
            Self::Protocol { .. } => ErrorData::internal_error(self.to_string(), None),
        }
    }
}

impl ToMcpError for ListClimbsError {
    fn to_mcp_error(&self) -> ErrorData {
        ErrorData::internal_error(self.to_string(), None)
    }
}

impl ToMcpError for ReadClimbError {
    fn to_mcp_error(&self) -> ErrorData {
        match self {
            Self::ClimbNotFound { .. } => ErrorData::invalid_params(
                format!("{self}. Call `list_climbs` to find its ID."),
                None,
            ),
            Self::DecodeState { .. } | Self::Io(_) => {
                ErrorData::internal_error(self.to_string(), None)
            }
        }
    }
}

impl ToMcpError for UnknownRound {
    fn to_mcp_error(&self) -> ErrorData {
        ErrorData::invalid_params(self.to_string(), None)
    }
}

impl ToMcpError for InspectConfigError {
    fn to_mcp_error(&self) -> ErrorData {
        match self {
            Self::Repository(_) | Self::Config(_) | Self::Settings(_) => {
                ErrorData::invalid_params(self.to_string(), None)
            }
            Self::Credentials(err) => err.to_mcp_error(),
        }
    }
}

impl ToMcpError for StartClimbError {
    fn to_mcp_error(&self) -> ErrorData {
        match self {
            Self::Repository(_) | Self::ResolveSettings(_) => {
                ErrorData::invalid_params(self.to_string(), None)
            }
            Self::Jj(err) => jj_mcp_error(err),
            Self::T3(err) => err.to_mcp_error(),
            Self::Launch { .. } | Self::StoreWrite(_) => {
                ErrorData::internal_error(self.to_string(), None)
            }
        }
    }
}

impl ToMcpError for OpenClimbError {
    fn to_mcp_error(&self) -> ErrorData {
        match self {
            Self::AlreadyFinished(_) => ErrorData::invalid_params(
                format!("{self}. Call `climb_status` to see how it ended."),
                None,
            ),
            Self::Lock(_) => ErrorData::internal_error(self.to_string(), None),
            Self::ReadClimb(err) => err.to_mcp_error(),
            Self::Config(_) => ErrorData::invalid_params(self.to_string(), None),
            Self::T3(err) => err.to_mcp_error(),
        }
    }
}

impl ToMcpError for CancelClimbError {
    fn to_mcp_error(&self) -> ErrorData {
        match self {
            Self::Open(err) => err.to_mcp_error(),
            Self::StoreWrite(_) => ErrorData::internal_error(self.to_string(), None),
        }
    }
}

fn callback_open_error(err: &OpenClimbError) -> ErrorData {
    if let OpenClimbError::AlreadyFinished(_) = err {
        return stale_callback_mcp_error(err);
    }
    err.to_mcp_error()
}

impl ToMcpError for ReportStepDoneError {
    fn to_mcp_error(&self) -> ErrorData {
        match self {
            Self::Open(err) => callback_open_error(err),
            Self::Step(_) => stale_callback_mcp_error(self),
            Self::WrongCallback { .. } | Self::CommitTree(_) => {
                ErrorData::invalid_params(self.to_string(), None)
            }
            Self::Jj(err) => jj_mcp_error(err),
            Self::ResolveBookmark(_) => ErrorData::invalid_params(self.to_string(), None),
            Self::StoreWrite(_) => ErrorData::internal_error(self.to_string(), None),
        }
    }
}

impl ToMcpError for ReportComparisonError {
    fn to_mcp_error(&self) -> ErrorData {
        match self {
            Self::Open(err) => callback_open_error(err),
            Self::Report(ComparisonReportError::Step(_)) => stale_callback_mcp_error(self),
            Self::Report(ComparisonReportError::WrongStepKind { .. }) => {
                ErrorData::invalid_params(self.to_string(), None)
            }
            Self::StoreWrite(_) => ErrorData::internal_error(self.to_string(), None),
        }
    }
}

fn jj_mcp_error(err: &JjError) -> ErrorData {
    match err {
        JjError::Spawn { .. } => ErrorData::internal_error(
            format!("{err}. Run `nar-hill-climb doctor` to check the jj installation."),
            None,
        ),
        JjError::Revision { .. }
        | JjError::InvalidBookmark { .. }
        | JjError::BookmarkInUse { .. } => ErrorData::invalid_params(err.to_string(), None),
        _ => ErrorData::internal_error(err.to_string(), None),
    }
}

fn stale_callback_mcp_error(err: &impl std::fmt::Display) -> ErrorData {
    ErrorData::invalid_params(format!("{err}. End your turn without calling again."), None)
}

fn encode_json<T: Serialize>(value: &T) -> Result<String, ErrorData> {
    serde_json::to_string(value).map_err(|err| {
        EncodeResponseError {
            detail: err.to_string(),
        }
        .to_mcp_error()
    })
}

#[derive(Clone)]
pub struct HillClimbMcpServer {
    orchestrator: Orchestrator,
}

impl HillClimbMcpServer {
    #[must_use]
    pub const fn new(orchestrator: Orchestrator) -> Self {
        Self { orchestrator }
    }

    #[must_use]
    pub fn registered_tools() -> Vec<rmcp::model::Tool> {
        Self::tool_router().list_all()
    }
}

#[tool_router]
impl HillClimbMcpServer {
    #[tool(
        description = "Start a climb in separate T3 Code threads. Pass just repo_path to use saved defaults, or override them for this climb."
    )]
    async fn start_climb(
        &self,
        Parameters(params): Parameters<StartClimbParams>,
    ) -> Result<String, ErrorData> {
        let input = StartClimbInput {
            repo_path: PathBuf::from(params.repo_path),
            target_path: params.target_path,
            start_from: params.start_from,
            bookmark: params.bookmark,
            origin_thread_id: params.origin_thread_id,
            overrides: params.overrides,
        };
        let output = self
            .orchestrator
            .start_climb(input)
            .await
            .map_err(|err| err.to_mcp_error())?;
        encode_json(&StartClimbToolOutput::from(output))
    }

    #[tool(
        description = "See the default rotation, limits and any missing setup. Pass repo_path to include project defaults."
    )]
    async fn climb_config(
        &self,
        Parameters(params): Parameters<RepoParams>,
    ) -> Result<String, ErrorData> {
        let inspection = self
            .orchestrator
            .inspect_config(params.repo_path.as_deref())
            .map_err(|err| err.to_mcp_error())?;
        encode_json(&inspection)
    }

    #[tool(
        description = "Find active and past climbs, most recent first. Pass repo_path to see one repository."
    )]
    async fn list_climbs(
        &self,
        Parameters(params): Parameters<RepoParams>,
    ) -> Result<String, ErrorData> {
        let climbs = self.orchestrator.list().map_err(|err| err.to_mcp_error())?;
        encode_json(&ListClimbsOutput::new(&climbs, params.repo_path.as_deref()))
    }

    #[tool(
        description = "See progress, changes and why a climb stopped. Pass round for votes and thread links."
    )]
    async fn climb_status(
        &self,
        Parameters(params): Parameters<StatusParams>,
    ) -> Result<String, ErrorData> {
        let summary = self
            .orchestrator
            .status(&params.climb_id)
            .map_err(|err| err.to_mcp_error())?;
        if let Some(round) = params.round {
            let detail = RoundDetail::new(&summary, round).map_err(|err| err.to_mcp_error())?;
            encode_json(&detail)
        } else {
            encode_json(&ClimbOverview::new(&summary))
        }
    }

    #[tool(
        description = "Stop a running climb and discard the unfinished round. Completed rounds stay on the result bookmark."
    )]
    async fn cancel_climb(
        &self,
        Parameters(params): Parameters<ClimbIdParams>,
    ) -> Result<String, ErrorData> {
        let summary = self
            .orchestrator
            .cancel(&params.climb_id)
            .await
            .map_err(|err| err.to_mcp_error())?;
        encode_json(&summary)
    }

    #[tool(
        description = "Climbers and mergers only. Report completion with the token from your instructions."
    )]
    async fn report_step_done(
        &self,
        Parameters(params): Parameters<ReportStepDoneParams>,
    ) -> Result<String, ErrorData> {
        self.orchestrator
            .report_step_done(&params.climb_id, &params.step_token)
            .await
            .map_err(|err| err.to_mcp_error())?;
        Ok(STEP_RECORDED.into())
    }

    #[tool(
        description = "Comparers only. Submit your verdict with the token from your instructions."
    )]
    async fn report_comparison(
        &self,
        Parameters(params): Parameters<ReportComparisonParams>,
    ) -> Result<String, ErrorData> {
        self.orchestrator
            .report_comparison(
                &params.climb_id,
                &params.step_token,
                params.winner,
                params.gap,
            )
            .await
            .map_err(|err| err.to_mcp_error())?;
        Ok(VERDICT_RECORDED.into())
    }
}

#[tool_handler]
#[allow(clippy::unused_async_trait_impl)]
impl ServerHandler for HillClimbMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions(SERVER_INSTRUCTIONS)
    }
}

pub async fn serve_stdio(orchestrator: Orchestrator) -> Result<(), McpServeError> {
    let server = HillClimbMcpServer::new(orchestrator);
    let running = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|err| McpServeError::Start {
            detail: err.to_string(),
        })?;
    let _ = running
        .waiting()
        .await
        .map_err(|err| McpServeError::Terminated {
            detail: err.to_string(),
        })?;
    Ok(())
}
