use crate::diagnostics::{Warning, diagnostics};
use crate::infra::fs::{AtomicWriteError, write_atomic};
use crate::infra::time;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use nar_hill_climb_core::UnixTimestamp;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const REFRESH_BEFORE_EXPIRY_SECS: i64 = 60;
const OAUTH_CALLBACK_TIMEOUT: Duration = Duration::from_secs(300);

diagnostics! { InvalidUrl {
    missing_scheme() => "missing scheme";
    missing_host() => "missing host";
}}

diagnostics! { DiscoveryFailure {
    request(error: reqwest::Error) => "{error}";
    resource_metadata(error: reqwest::Error) => "invalid protected resource metadata: {error}";
    no_authority() => "protected resource lists no authorization server";
    server_metadata(error: reqwest::Error) => "invalid authorization server metadata: {error}";
    no_registration() => "authorization server does not advertise dynamic client registration";
    registration_failed(error: reqwest::Error) => "client registration failed: {error}";
    registration_rejected(error: reqwest::Error) => "client registration rejected: {error}";
    registration_response(error: reqwest::Error) => "invalid client registration response: {error}";
}}

diagnostics! { ListenerFailure {
    bind(error: std::io::Error) => "failed to bind loopback listener: {error}";
    port(error: std::io::Error) => "failed to read loopback port: {error}";
    accept(error: std::io::Error) => "failed accepting OAuth callback: {error}";
    read(error: std::io::Error) => "failed reading OAuth callback: {error}";
}}

diagnostics! { InvalidCallback {
    state_mismatch() => "OAuth state parameter mismatch";
    missing_code() => "OAuth callback missing authorization code";
}}

diagnostics! { TokenFailure {
    request(error: reqwest::Error) => "{error}";
    response(error: reqwest::Error) => "invalid token response: {error}";
}}

diagnostics! { RefreshFailure {
    request(error: reqwest::Error) => "{error}";
    response(error: reqwest::Error) => "invalid refresh response: {error}";
}}

diagnostics! { LoginNotice {
    approve(url: &str) => "Approve access in your browser. If the page didn’t open, use this link.\n{url}\n";
    open(url: &str) => "Open this link in a browser on this machine to approve access to T3 Code.\n{url}\n";
    instructions() => "1. Get a sign-in code from T3 Code → Settings → Sharing & access or run `t3 auth pairing create`.\n2. Choose Full access so workers can edit files and run commands without waiting for approval.";
    browser_failed(error: std::io::Error) => "Could not open the browser ({error}). Use the link above.";
    waiting() => "\nWaiting up to 5 minutes for approval…";
}}

diagnostics! { CallbackPage {
    not_found() => "Not found";
    denied() => "<h1>Access declined</h1><p>Return to your terminal and run <code>nar-hill-climb login</code> if you want to try again.</p>";
    mismatch() => "<h1>This link belongs to a different login</h1><p>Run <code>nar-hill-climb login</code> again and use the new link.</p>";
    connected() => "<h1>Approval received</h1><p>Return to your terminal to confirm that nar-hill-climb connected to T3 Code.</p>";
}}

#[derive(Debug, thiserror::Error)]
pub enum CredentialError {
    #[error("Cannot read the T3 Code login at `{path}`. {detail}")]
    Read { path: PathBuf, detail: String },
    #[error(
        "Invalid T3 Code login at `{path}` ({detail}). Run `nar-hill-climb login` to replace it."
    )]
    Parse { path: PathBuf, detail: String },
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("Run `nar-hill-climb login` and approve access to T3 Code in your browser.")]
    NotLoggedIn,
    #[error("Your T3 Code login expired. Run `nar-hill-climb login` to sign in again.")]
    MissingRefreshToken,
    #[error(
        "T3 Code refused the saved login ({status}). Run `nar-hill-climb login` to sign in again."
    )]
    RefusedLogin { status: String },
    #[error(
        "Could not renew the T3 Code login ({detail}). Check that T3 Code is running and try `nar-hill-climb login`."
    )]
    RefreshFailed { detail: RefreshFailure },
    #[error("Could not save the T3 Code login. {detail}")]
    SaveCredentials { detail: SaveCredentialsError },
}

#[derive(Debug, thiserror::Error)]
pub enum LoginError {
    #[error("Invalid T3 Code URL `{url}` ({reason}). Include the scheme and /mcp path.")]
    InvalidUrl { url: String, reason: InvalidUrl },
    #[error(
        "Could not reach T3 Code at {origin} ({detail}). Start T3 Code or use `login --url <mcp_url>` if it listens elsewhere."
    )]
    Unreachable { origin: String, detail: String },
    #[error(
        "Could not start login at {url} ({detail}). Check that `--url` points to T3 Code's /mcp endpoint."
    )]
    Discovery {
        url: String,
        detail: DiscoveryFailure,
    },
    #[error("Could not receive the browser's reply. {detail}")]
    CallbackListener { detail: ListenerFailure },
    #[error("Browser approval expired after 5 minutes. Run `nar-hill-climb login` again.")]
    Timeout,
    #[error("T3 Code denied access ({error}). Run `nar-hill-climb login` to try again.")]
    Denied { error: String },
    #[error("Invalid login response ({detail}). Start a new login.")]
    InvalidCallback { detail: InvalidCallback },
    #[error("Could not finish signing in to T3 Code. {detail}")]
    TokenExchange { detail: TokenFailure },
    #[error("Could not save the T3 Code login. {detail}")]
    SaveCredentials { detail: SaveCredentialsError },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredOAuthCredentials {
    pub mcp_url: String,
    pub token_endpoint: String,
    pub client_id: String,
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_unix_secs: Option<UnixTimestamp>,
}

impl StoredOAuthCredentials {
    pub fn load_optional(path: &Path) -> Result<Option<Self>, CredentialError> {
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(path).map_err(|err| CredentialError::Read {
            path: path.to_path_buf(),
            detail: err.to_string(),
        })?;
        let creds = serde_json::from_slice(&bytes).map_err(|err| CredentialError::Parse {
            path: path.to_path_buf(),
            detail: err.to_string(),
        })?;
        Ok(Some(creds))
    }

    pub fn save(&self, path: &Path) -> Result<(), SaveCredentialsError> {
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|err| SaveCredentialsError::Encode {
                detail: err.to_string(),
            })?;
        write_atomic(path, &bytes)?;
        Ok(())
    }

    #[must_use]
    pub fn needs_refresh(&self, now: UnixTimestamp) -> bool {
        self.expires_at_unix_secs
            .is_some_and(|exp| now.saturating_add_secs(REFRESH_BEFORE_EXPIRY_SECS) >= exp)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SaveCredentialsError {
    #[error("Could not encode credentials. {detail}")]
    Encode { detail: String },
    #[error(transparent)]
    Write(#[from] AtomicWriteError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredOAuth {
    pub resource: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub registration_endpoint: String,
    pub scope: String,
}

#[derive(Debug, Deserialize)]
struct ProtectedResourceMetadata {
    resource: String,
    authorization_servers: Vec<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct AuthorizationServerMetadata {
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: Option<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ClientRegistrationResponse {
    client_id: String,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
}

pub async fn discover_oauth(
    client: &reqwest::Client,
    mcp_url: &str,
) -> Result<DiscoveredOAuth, LoginError> {
    let origin = extract_origin(mcp_url)?;
    let prm_url = format!("{origin}/.well-known/oauth-protected-resource");
    let prm: ProtectedResourceMetadata = client
        .get(&prm_url)
        .send()
        .await
        .map_err(|err| LoginError::Unreachable {
            origin: origin.clone(),
            detail: err.to_string(),
        })?
        .error_for_status()
        .map_err(|err| LoginError::Discovery {
            url: prm_url.clone(),
            detail: DiscoveryFailure::request(err),
        })?
        .json()
        .await
        .map_err(|err| LoginError::Discovery {
            url: prm_url.clone(),
            detail: DiscoveryFailure::resource_metadata(err),
        })?;

    let auth_server = prm
        .authorization_servers
        .first()
        .ok_or_else(|| LoginError::Discovery {
            url: prm_url.clone(),
            detail: DiscoveryFailure::no_authority(),
        })?;
    let auth_origin = auth_server.trim_end_matches('/');
    let asm_url = format!("{auth_origin}/.well-known/oauth-authorization-server");
    let asm: AuthorizationServerMetadata = client
        .get(&asm_url)
        .send()
        .await
        .map_err(|err| LoginError::Discovery {
            url: asm_url.clone(),
            detail: DiscoveryFailure::request(err),
        })?
        .error_for_status()
        .map_err(|err| LoginError::Discovery {
            url: asm_url.clone(),
            detail: DiscoveryFailure::request(err),
        })?
        .json()
        .await
        .map_err(|err| LoginError::Discovery {
            url: asm_url.clone(),
            detail: DiscoveryFailure::server_metadata(err),
        })?;

    let registration_endpoint = asm
        .registration_endpoint
        .ok_or_else(|| LoginError::Discovery {
            url: asm_url,
            detail: DiscoveryFailure::no_registration(),
        })?;

    let scopes = if !prm.scopes_supported.is_empty() {
        prm.scopes_supported
    } else if !asm.scopes_supported.is_empty() {
        asm.scopes_supported
    } else {
        vec![
            "orchestration:read".to_owned(),
            "orchestration:operate".to_owned(),
        ]
    };

    Ok(DiscoveredOAuth {
        resource: prm.resource,
        authorization_endpoint: asm.authorization_endpoint,
        token_endpoint: asm.token_endpoint,
        registration_endpoint,
        scope: scopes.join(" "),
    })
}

async fn register_client(
    http: &reqwest::Client,
    endpoint: &str,
    redirect_uri: &str,
) -> Result<ClientRegistrationResponse, LoginError> {
    let registration_body = serde_json::json!({
        "client_name": "nar-hill-climb",
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });

    http.post(endpoint)
        .json(&registration_body)
        .send()
        .await
        .map_err(|err| LoginError::Discovery {
            url: endpoint.to_owned(),
            detail: DiscoveryFailure::registration_failed(err),
        })?
        .error_for_status()
        .map_err(|err| LoginError::Discovery {
            url: endpoint.to_owned(),
            detail: DiscoveryFailure::registration_rejected(err),
        })?
        .json()
        .await
        .map_err(|err| LoginError::Discovery {
            url: endpoint.to_owned(),
            detail: DiscoveryFailure::registration_response(err),
        })
}

pub async fn run_browser_login(
    mcp_url: &str,
    save_path: &Path,
    open_browser: bool,
) -> Result<StoredOAuthCredentials, LoginError> {
    let http = reqwest::Client::new();
    let discovered = discover_oauth(&http, mcp_url).await?;

    let listener =
        TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|err| LoginError::CallbackListener {
                detail: ListenerFailure::bind(err),
            })?;
    let local_addr = listener
        .local_addr()
        .map_err(|err| LoginError::CallbackListener {
            detail: ListenerFailure::port(err),
        })?;
    let redirect_uri = format!("http://127.0.0.1:{}/callback", local_addr.port());

    let registered =
        register_client(&http, &discovered.registration_endpoint, &redirect_uri).await?;

    let verifier = random_urlsafe(32);
    let challenge = pkce_s256(&verifier);
    let expected_state = random_urlsafe(24);

    let authorize_url = build_authorize_url(
        &discovered,
        &registered.client_id,
        &redirect_uri,
        &challenge,
        &expected_state,
    );

    let invitation = if open_browser {
        LoginNotice::approve(&authorize_url)
    } else {
        LoginNotice::open(&authorize_url)
    };
    eprintln!("{invitation}");
    eprintln!("{}", LoginNotice::instructions());
    if open_browser && let Err(err) = open::that(&authorize_url) {
        eprintln!("{}", LoginNotice::browser_failed(err));
    }
    eprintln!("{}", LoginNotice::waiting());

    let code = await_loopback_callback(&listener, &expected_state).await?;

    let token_form = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect_uri.as_str()),
        ("client_id", registered.client_id.as_str()),
        ("code_verifier", verifier.as_str()),
        ("resource", discovered.resource.as_str()),
    ];

    let token: TokenResponse = http
        .post(&discovered.token_endpoint)
        .form(&token_form)
        .send()
        .await
        .map_err(|err| LoginError::TokenExchange {
            detail: TokenFailure::request(err),
        })?
        .error_for_status()
        .map_err(|err| LoginError::TokenExchange {
            detail: TokenFailure::request(err),
        })?
        .json()
        .await
        .map_err(|err| LoginError::TokenExchange {
            detail: TokenFailure::response(err),
        })?;

    let now = time::now();
    let creds = StoredOAuthCredentials {
        mcp_url: mcp_url.to_owned(),
        token_endpoint: discovered.token_endpoint,
        client_id: registered.client_id,
        access_token: token.access_token,
        refresh_token: token.refresh_token,
        expires_at_unix_secs: token.expires_in.map(|secs| now.saturating_add_secs(secs)),
    };
    creds
        .save(save_path)
        .map_err(|err| LoginError::SaveCredentials { detail: err })?;
    Ok(creds)
}

pub async fn refresh_credentials(
    client: &reqwest::Client,
    creds: &StoredOAuthCredentials,
    save_path: &Path,
) -> Result<StoredOAuthCredentials, AuthError> {
    let refresh_token = creds
        .refresh_token
        .as_deref()
        .ok_or(AuthError::MissingRefreshToken)?;

    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", creds.client_id.as_str()),
    ];
    let token: TokenResponse = client
        .post(&creds.token_endpoint)
        .form(&form)
        .send()
        .await
        .map_err(|err| AuthError::RefreshFailed {
            detail: RefreshFailure::request(err),
        })?
        .error_for_status()
        .map_err(|err| AuthError::RefreshFailed {
            detail: RefreshFailure::request(err),
        })?
        .json()
        .await
        .map_err(|err| AuthError::RefreshFailed {
            detail: RefreshFailure::response(err),
        })?;

    let now = time::now();
    let updated = StoredOAuthCredentials {
        mcp_url: creds.mcp_url.clone(),
        token_endpoint: creds.token_endpoint.clone(),
        client_id: creds.client_id.clone(),
        access_token: token.access_token,
        refresh_token: token.refresh_token.or_else(|| creds.refresh_token.clone()),
        expires_at_unix_secs: token.expires_in.map(|secs| now.saturating_add_secs(secs)),
    };
    updated
        .save(save_path)
        .map_err(|err| AuthError::SaveCredentials { detail: err })?;
    Ok(updated)
}

fn build_authorize_url(
    discovered: &DiscoveredOAuth,
    client_id: &str,
    redirect_uri: &str,
    challenge: &str,
    state: &str,
) -> String {
    let query = [
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("scope", discovered.scope.as_str()),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("state", state),
        ("resource", discovered.resource.as_str()),
    ]
    .into_iter()
    .map(|(k, v)| format!("{k}={}", percent_encode(v)))
    .collect::<Vec<_>>()
    .join("&");
    format!("{}?{query}", discovered.authorization_endpoint)
}

async fn await_loopback_callback(
    listener: &TcpListener,
    expected_state: &str,
) -> Result<String, LoginError> {
    tokio::time::timeout(
        OAUTH_CALLBACK_TIMEOUT,
        accept_callback_loop(listener, expected_state),
    )
    .await
    .map_err(|_| LoginError::Timeout)?
}

async fn accept_callback_loop(
    listener: &TcpListener,
    expected_state: &str,
) -> Result<String, LoginError> {
    loop {
        let (mut stream, _) =
            listener
                .accept()
                .await
                .map_err(|err| LoginError::CallbackListener {
                    detail: ListenerFailure::accept(err),
                })?;
        let mut buf = [0_u8; 8192];
        let n = stream
            .read(&mut buf)
            .await
            .map_err(|err| LoginError::CallbackListener {
                detail: ListenerFailure::read(err),
            })?;
        if n == 0 {
            continue;
        }
        let request = String::from_utf8_lossy(buf.get(..n).unwrap_or_default());
        let first_line = request.lines().next().unwrap_or_default();
        let target = first_line.split_whitespace().nth(1).unwrap_or_default();
        let (path, query_str) = target.split_once('?').unwrap_or((target, ""));
        if path != "/callback" {
            if let Err(err) =
                write_http_html(&mut stream, "404 Not Found", CallbackPage::not_found()).await
            {
                Warning::not_found_page(path, err).emit();
            }
            continue;
        }

        let params = parse_query(query_str);
        if let Some(error) = params.get("error") {
            if let Err(err) =
                write_http_html(&mut stream, "400 Bad Request", CallbackPage::denied()).await
            {
                Warning::denial_page(err).emit();
            }
            return Err(LoginError::Denied {
                error: error.clone(),
            });
        }

        let state = params.get("state").map_or_default(String::as_str);
        if state != expected_state {
            if let Err(err) =
                write_http_html(&mut stream, "400 Bad Request", CallbackPage::mismatch()).await
            {
                Warning::mismatch_page(err).emit();
            }
            return Err(LoginError::InvalidCallback {
                detail: InvalidCallback::state_mismatch(),
            });
        }

        let code = params
            .get("code")
            .cloned()
            .ok_or_else(|| LoginError::InvalidCallback {
                detail: InvalidCallback::missing_code(),
            })?;

        if let Err(err) = write_http_html(&mut stream, "200 OK", CallbackPage::connected()).await {
            Warning::success_page(err).emit();
        }

        return Ok(code);
    }
}

async fn write_http_html(
    stream: &mut tokio::net::TcpStream,
    status: &str,
    page: CallbackPage,
) -> Result<(), std::io::Error> {
    let body = page.to_string();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.flush().await
}

fn extract_origin(url: &str) -> Result<String, LoginError> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| LoginError::InvalidUrl {
            url: url.to_owned(),
            reason: InvalidUrl::missing_scheme(),
        })?;
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() {
        return Err(LoginError::InvalidUrl {
            url: url.to_owned(),
            reason: InvalidUrl::missing_host(),
        });
    }
    Ok(format!("{scheme}://{authority}"))
}

fn random_urlsafe(len_bytes: usize) -> String {
    let mut bytes = vec![0_u8; len_bytes];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn pkce_s256(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(upper_hex_nibble(byte >> 4));
            out.push(upper_hex_nibble(byte & 0x0F));
        }
    }
    out
}

const fn upper_hex_nibble(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'A' + (n - 10)) as char,
        _ => '0',
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0_usize;
    while let Some(&b) = bytes.get(i) {
        if b == b'+' {
            out.push(b' ');
            i = i.saturating_add(1);
        } else if b == b'%'
            && let (Some(&hi), Some(&lo)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(h), Some(l)) = (hex_val(hi), hex_val(lo))
        {
            out.push((h << 4) | l);
            i = i.saturating_add(3);
        } else {
            out.push(b);
            i = i.saturating_add(1);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_query(query: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(percent_decode(k), percent_decode(v));
        }
    }
    map
}
