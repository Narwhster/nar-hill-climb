use crate::diagnostics::{Warning, diagnostics};
use crate::infra::time;
use core::sync::atomic::{AtomicU64, Ordering};
use nar_hill_climb_core::{
    EnvironmentId, ModelId, ModelOptionValue, ProjectId, ProviderInstanceId, ThreadId,
    ThreadMessage, ThreadPlacement, WorkerRequest,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

use super::oauth::{AuthError, CredentialError, StoredOAuthCredentials, refresh_credentials};

diagnostics! { ProtocolFailure {
    encode(error: serde_json::Error) => "Could not encode the request. {error}";
    unexpected_response(error: serde_json::Error) => "Unexpected response from T3 Code ({error}).";
    read_body(error: reqwest::Error) => "Could not read the response. {error}";
    status(status: reqwest::StatusCode, body: String) => "HTTP {status}. {body}";
    transport(error: reqwest::Error) => "{error}";
    missing_payload() => "Expected an MCP response. Check the /mcp URL with `nar-hill-climb doctor`.";
    invalid_json(error: serde_json::Error) => "Invalid JSON response ({error}).";
}}

#[derive(Debug, thiserror::Error)]
pub enum T3Error {
    #[error("Could not reach T3 Code at {endpoint}. {detail}")]
    Unreachable { endpoint: String, detail: String },
    #[error("T3 Code could not complete `{operation}`. {detail}")]
    Protocol {
        operation: String,
        detail: ProtocolFailure,
    },
    #[error("T3 Code rejected `{tool}`. {detail}")]
    Rejected { tool: String, detail: String },
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Credentials(#[from] CredentialError),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub provider_instance_id: ProviderInstanceId,
    pub models: Vec<ProviderModel>,
    #[serde(default)]
    pub omitted_models: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct ProviderModel {
    pub id: ModelId,
}

#[derive(Debug, Clone)]
pub struct LaunchedThread {
    pub thread_id: ThreadId,
    pub link: Option<String>,
}

#[derive(Debug, Clone)]
pub struct T3McpClient {
    http: reqwest::Client,
    mcp_url: String,
    creds: Arc<Mutex<StoredOAuthCredentials>>,
    session_id: Arc<Mutex<Option<String>>>,
    next_rpc_id: Arc<AtomicU64>,
    oauth_path: PathBuf,
}

impl T3McpClient {
    pub fn from_stored_credentials(oauth_path: PathBuf) -> Result<Self, T3Error> {
        let creds =
            StoredOAuthCredentials::load_optional(&oauth_path)?.ok_or(AuthError::NotLoggedIn)?;
        let mcp_url = creds.mcp_url.clone();
        Ok(Self {
            http: reqwest::Client::new(),
            mcp_url,
            creds: Arc::new(Mutex::new(creds)),
            session_id: Arc::new(Mutex::new(None)),
            next_rpc_id: Arc::new(AtomicU64::new(1)),
            oauth_path,
        })
    }

    #[must_use]
    pub fn mcp_url(&self) -> &str {
        &self.mcp_url
    }

    pub async fn check_connection(&self) -> Result<Option<EnvironmentId>, T3Error> {
        let resp: EnvironmentReadResponse = self
            .call_tool_typed("t3_environment_read", &EmptyArgs {})
            .await?;
        Ok(resp.environment_id)
    }

    pub async fn workers_have_server(&self) -> Result<bool, T3Error> {
        #[derive(Deserialize)]
        struct Servers {
            servers: BTreeMap<String, Server>,
        }
        #[derive(Deserialize)]
        struct Server {
            enabled: Option<bool>,
            command: Option<PathBuf>,
        }

        let reply: Servers = self
            .call_tool_typed("t3_mcp_servers_read", &EmptyArgs {})
            .await?;
        Ok(reply.servers.iter().any(|(name, server)| {
            server.enabled != Some(false)
                && (name == "nar-hill-climb"
                    || server
                        .command
                        .as_deref()
                        .and_then(Path::file_stem)
                        .is_some_and(|bin| bin == "nar-hill-climb"))
        }))
    }

    pub async fn providers(&self) -> Result<Vec<Provider>, T3Error> {
        #[derive(Deserialize)]
        struct Catalog {
            providers: Vec<Provider>,
        }
        let catalog: Catalog = self
            .call_tool_typed("orchestrator_capabilities", &EmptyArgs {})
            .await?;
        Ok(catalog.providers)
    }

    pub async fn thread_is_running(
        &self,
        thread_id: &ThreadId,
        environment_id: Option<&EnvironmentId>,
    ) -> Result<bool, T3Error> {
        let thread = self.read_thread(thread_id, environment_id).await?;
        Ok(thread.is_some_and(|info| info.is_running()))
    }

    pub async fn launch_thread(
        &self,
        repo_path: &Path,
        req: &WorkerRequest,
    ) -> Result<LaunchedThread, T3Error> {
        let target = req.target();
        let project_id = match req.placement() {
            ThreadPlacement::Scratch => None,
            ThreadPlacement::Repository => self.find_project_id(repo_path).await?,
        };
        let scratch = project_id.is_none().then_some(true);

        let args = ThreadLaunchArgs {
            title: req.title(),
            message: req.prompt(),
            project_id: project_id.as_ref(),
            scratch,
            model_selection: ModelSelectionArgs {
                model: &target.model,
                instance_id: &target.provider_instance_id,
                options: &target.options,
            },
        };

        let result: ThreadLaunchResponse = self.call_tool_typed("t3_thread_launch", &args).await?;
        Ok(LaunchedThread {
            thread_id: result.thread_id,
            link: result.link,
        })
    }

    pub async fn send_message(
        &self,
        thread_id: &ThreadId,
        environment_id: Option<&EnvironmentId>,
        message: &ThreadMessage,
    ) -> Result<(), T3Error> {
        self.call_tool_unit(
            "t3_thread_send",
            &ThreadSendArgs {
                thread_id,
                message: message.as_str(),
                mode: "auto",
                environment_id,
            },
        )
        .await
    }

    pub async fn interrupt_thread(
        &self,
        thread_id: &ThreadId,
        environment_id: Option<&EnvironmentId>,
    ) -> Result<(), T3Error> {
        self.call_tool_unit(
            "t3_thread_interrupt",
            &ThreadInterruptArgs {
                thread_id,
                stop: true,
                environment_id,
            },
        )
        .await
    }

    pub async fn archive_thread(
        &self,
        thread_id: &ThreadId,
        environment_id: Option<&EnvironmentId>,
    ) -> Result<(), T3Error> {
        self.call_tool_unit(
            "t3_thread_organize",
            &ThreadOrganizeArgs {
                thread_id,
                action: "archive",
                environment_id,
            },
        )
        .await
    }

    async fn read_thread(
        &self,
        thread_id: &ThreadId,
        environment_id: Option<&EnvironmentId>,
    ) -> Result<Option<ThreadInfo>, T3Error> {
        let resp: ThreadReadResponse = self
            .call_tool_typed(
                "t3_thread_read",
                &ThreadReadArgs {
                    thread_id,
                    limit: 1,
                    environment_id,
                },
            )
            .await?;
        Ok(resp.thread)
    }

    async fn call_tool_typed<Req: Serialize, Resp: DeserializeOwned>(
        &self,
        tool_name: &str,
        arguments: &Req,
    ) -> Result<Resp, T3Error> {
        let raw_args = serde_json::to_value(arguments).map_err(|err| T3Error::Protocol {
            operation: tool_name.to_owned(),
            detail: ProtocolFailure::encode(err),
        })?;
        let value = self.call_tool(tool_name, raw_args).await?;
        serde_json::from_value(value).map_err(|err| T3Error::Protocol {
            operation: tool_name.to_owned(),
            detail: ProtocolFailure::unexpected_response(err),
        })
    }

    async fn call_tool_unit<Req: Serialize>(
        &self,
        tool_name: &str,
        arguments: &Req,
    ) -> Result<(), T3Error> {
        let raw_args = serde_json::to_value(arguments).map_err(|err| T3Error::Protocol {
            operation: tool_name.to_owned(),
            detail: ProtocolFailure::encode(err),
        })?;
        let _ = self.call_tool(tool_name, raw_args).await?;
        Ok(())
    }

    async fn access_token(&self) -> Result<String, T3Error> {
        let mut creds = self.creds.lock().await;
        if creds.needs_refresh(time::now()) {
            let refreshed = refresh_credentials(&self.http, &creds, &self.oauth_path).await?;
            *creds = refreshed;
        }
        Ok(creds.access_token.clone())
    }

    async fn ensure_session(&self, token: &str) -> Result<Option<String>, T3Error> {
        let mut guard = self.session_id.lock().await;
        if let Some(existing) = guard.clone() {
            return Ok(Some(existing));
        }

        let rpc_id = self.next_rpc_id.fetch_add(1, Ordering::Relaxed);
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {
                    "name": "nar-hill-climb",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }
        });
        let init_resp = self
            .http
            .post(&self.mcp_url)
            .bearer_auth(token)
            .header("Accept", "application/json, text/event-stream")
            .json(&init_req)
            .send()
            .await
            .map_err(|err| T3Error::Unreachable {
                endpoint: self.mcp_url.clone(),
                detail: err.to_string(),
            })?;
        let status = init_resp.status();
        let session_id = init_resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let init_body = init_resp.text().await.map_err(|err| T3Error::Protocol {
            operation: "initialize".to_owned(),
            detail: ProtocolFailure::read_body(err),
        })?;
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(AuthError::RefusedLogin {
                status: status.to_string(),
            }
            .into());
        }
        if !status.is_success() {
            return Err(T3Error::Protocol {
                operation: "initialize".to_owned(),
                detail: ProtocolFailure::status(status, init_body),
            });
        }

        let mut notify_builder = self
            .http
            .post(&self.mcp_url)
            .bearer_auth(token)
            .header("Accept", "application/json, text/event-stream")
            .json(&json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized",
            }));
        if let Some(sid) = &session_id {
            notify_builder = notify_builder.header("Mcp-Session-Id", sid);
        }
        if let Err(err) = notify_builder.send().await {
            Warning::initialize(err).emit();
        }

        (*guard).clone_from(&session_id);
        Ok(session_id)
    }

    async fn call_tool(&self, tool_name: &str, arguments: Value) -> Result<Value, T3Error> {
        let token = self.access_token().await?;
        let session_id = self.ensure_session(&token).await?;
        let (status, body) = self
            .send_tool_call(&token, session_id.as_deref(), tool_name, &arguments)
            .await?;

        let cached_session_expired =
            status == reqwest::StatusCode::NOT_FOUND && session_id.is_some();
        if cached_session_expired {
            {
                let mut guard = self.session_id.lock().await;
                *guard = None;
            }
            let fresh_sid = self.ensure_session(&token).await?;
            let (retry_status, retry_body) = self
                .send_tool_call(&token, fresh_sid.as_deref(), tool_name, &arguments)
                .await?;
            if !retry_status.is_success() {
                return Err(T3Error::Protocol {
                    operation: tool_name.to_owned(),
                    detail: ProtocolFailure::status(retry_status, retry_body),
                });
            }
            return parse_mcp_tool_result(tool_name, &retry_body);
        }

        if !status.is_success() {
            return Err(T3Error::Protocol {
                operation: tool_name.to_owned(),
                detail: ProtocolFailure::status(status, body),
            });
        }

        parse_mcp_tool_result(tool_name, &body)
    }

    async fn send_tool_call(
        &self,
        token: &str,
        session_id: Option<&str>,
        tool_name: &str,
        arguments: &Value,
    ) -> Result<(reqwest::StatusCode, String), T3Error> {
        let rpc_id = self.next_rpc_id.fetch_add(1, Ordering::Relaxed);
        let mut call_builder = self
            .http
            .post(&self.mcp_url)
            .bearer_auth(token)
            .header("Accept", "application/json, text/event-stream")
            .json(&json!({
                "jsonrpc": "2.0",
                "id": rpc_id,
                "method": "tools/call",
                "params": {
                    "name": tool_name,
                    "arguments": arguments,
                }
            }));
        if let Some(sid) = session_id {
            call_builder = call_builder.header("Mcp-Session-Id", sid);
        }
        let resp = call_builder.send().await.map_err(|err| T3Error::Protocol {
            operation: tool_name.to_owned(),
            detail: ProtocolFailure::transport(err),
        })?;
        let resp_status = resp.status();
        let body = resp.text().await.map_err(|err| T3Error::Protocol {
            operation: tool_name.to_owned(),
            detail: ProtocolFailure::read_body(err),
        })?;
        Ok((resp_status, body))
    }

    async fn find_project_id(&self, repo_path: &Path) -> Result<Option<ProjectId>, T3Error> {
        let resp: ProjectListResponse = self
            .call_tool_typed("t3_project_list", &ProjectListArgs { limit: 200 })
            .await?;
        let canonical =
            std::fs::canonicalize(repo_path).unwrap_or_else(|_| repo_path.to_path_buf());
        for project in resp.projects {
            if let Some(root) = project.workspace_root {
                let p_canon = std::fs::canonicalize(&root).unwrap_or_else(|_| PathBuf::from(root));
                if p_canon == canonical
                    && let Some(id) = project.id
                {
                    return Ok(Some(id));
                }
            }
        }
        Ok(None)
    }
}

#[derive(Serialize)]
struct EmptyArgs {}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnvironmentReadResponse {
    #[serde(default)]
    environment_id: Option<EnvironmentId>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ThreadReadArgs<'a> {
    thread_id: &'a ThreadId,
    limit: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment_id: Option<&'a EnvironmentId>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadReadResponse {
    #[serde(default)]
    thread: Option<ThreadInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadInfo {
    #[serde(default)]
    active_run_id: Option<Value>,
    #[serde(default)]
    status: Option<String>,
}

impl ThreadInfo {
    fn is_running(&self) -> bool {
        self.active_run_id.is_some()
            || matches!(
                self.status.as_deref(),
                Some("running" | "queued" | "pending")
            )
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectListArgs {
    limit: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectListResponse {
    #[serde(default)]
    projects: Vec<ProjectInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectInfo {
    #[serde(default)]
    id: Option<ProjectId>,
    #[serde(default)]
    workspace_root: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelSelectionArgs<'a> {
    model: &'a ModelId,
    instance_id: &'a ProviderInstanceId,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    options: &'a BTreeMap<String, ModelOptionValue>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ThreadLaunchArgs<'a> {
    title: &'a str,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_id: Option<&'a ProjectId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scratch: Option<bool>,
    model_selection: ModelSelectionArgs<'a>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadLaunchResponse {
    thread_id: ThreadId,
    #[serde(default)]
    link: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ThreadSendArgs<'a> {
    thread_id: &'a ThreadId,
    message: &'a str,
    mode: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment_id: Option<&'a EnvironmentId>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ThreadInterruptArgs<'a> {
    thread_id: &'a ThreadId,
    stop: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment_id: Option<&'a EnvironmentId>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ThreadOrganizeArgs<'a> {
    thread_id: &'a ThreadId,
    action: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment_id: Option<&'a EnvironmentId>,
}

pub fn parse_mcp_tool_result(tool_name: &str, raw_body: &str) -> Result<Value, T3Error> {
    let trimmed = raw_body.trim();
    let json_payload = if trimmed.starts_with('{') {
        trimmed.to_owned()
    } else {
        let mut last_data = None;
        for line in trimmed.lines() {
            if let Some(rest) = line.strip_prefix("data:") {
                let candidate = rest.trim();
                if candidate.starts_with('{') {
                    last_data = Some(candidate.to_owned());
                }
            }
        }
        last_data.ok_or_else(|| T3Error::Protocol {
            operation: tool_name.to_owned(),
            detail: ProtocolFailure::missing_payload(),
        })?
    };

    let envelope: Value = serde_json::from_str(&json_payload).map_err(|err| T3Error::Protocol {
        operation: tool_name.to_owned(),
        detail: ProtocolFailure::invalid_json(err),
    })?;

    if let Some(err_obj) = envelope.get("error") {
        return Err(T3Error::Rejected {
            tool: tool_name.to_owned(),
            detail: err_obj
                .get("message")
                .and_then(Value::as_str)
                .map_or_else(|| err_obj.to_string(), str::to_owned),
        });
    }

    let result = envelope.get("result").cloned().unwrap_or(Value::Null);
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        return Err(T3Error::Rejected {
            tool: tool_name.to_owned(),
            detail: result
                .get("content")
                .and_then(Value::as_array)
                .and_then(|blocks| blocks.iter().find_map(|block| block.get("text")?.as_str()))
                .map_or_else(|| result.to_string(), str::to_owned),
        });
    }

    if let Some(structured) = result.get("structuredContent") {
        return Ok(structured.clone());
    }

    if let Some(text) = result
        .get("content")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str)
    {
        if let Ok(parsed) = serde_json::from_str::<Value>(text) {
            return Ok(parsed);
        }
        return Ok(json!({ "text": text }));
    }

    Ok(result)
}
