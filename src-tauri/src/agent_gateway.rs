//! Caller-key authenticated local gateway for managed Agent sessions.
//!
//! The gateway is the only local HTTP surface that accepts an Agent caller key.
//! It binds a loopback listener, authenticates the key, enforces the model grant,
//! forwards exactly once to the configured upstream, and appends attribution
//! evidence that never invents unknown channel or upstream request fields.

use axum::{
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use bytes::Buf as _;
use chrono::Utc;
use futures::StreamExt;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, sync::oneshot, task::JoinHandle};
use url::{Host, Url};
use uuid::Uuid;

#[cfg(test)]
use std::net::SocketAddr;

pub(crate) const GATEWAY_ADDR: &str = "127.0.0.1:43921";
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
const SCHEMA_VERSION: u32 = 1;
const CONFIG_DIR: &str = "agent-gateway";
const CONFIG_FILE: &str = "upstream.json";
const REQUEST_ID_HEADER: &str = "x-convia-request-id";
/// Absolute lifetime of one request: from the moment its headers are parsed,
/// through reading the request body, the upstream exchange, and the last
/// response byte. It always wins over every other deadline and is never reset.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(300);
/// Deadline from upstream submission to the first deliverable body event.
/// Response headers, SSE heartbeat comments, and empty role frames do not count.
const FIRST_EVENT_TIMEOUT: Duration = Duration::from_secs(60);
/// Maximum quiet period after the first deliverable event. Only semantic SSE
/// progress refreshes it: heartbeat comments, role-only frames, and partial
/// events leave it untouched.
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(45);
/// Internal cap for one buffered SSE event (and for one buffered non-stream
/// body while the first event is awaited). A peer that exceeds it is rejected
/// instead of growing gateway memory without bound.
const MAX_BUFFERED_EVENT_BYTES: usize = MAX_BODY_BYTES;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GatewayError {
    PortConflict,
    InvalidConfig,
    RandomUnavailable,
    Io,
}

impl std::fmt::Display for GatewayError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::PortConflict => "agent_gateway_port_conflict",
            Self::InvalidConfig => "agent_gateway_invalid_config",
            Self::RandomUnavailable => "agent_gateway_random_unavailable",
            Self::Io => "agent_gateway_io",
        })
    }
}

/// The immutable authorization attached to one caller key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CallerGrant {
    pub profile_id: String,
    pub route_revision: String,
    pub models: Vec<String>,
}

pub(crate) struct IssuedCallerKey {
    secret: String,
    key_id: Uuid,
}

impl IssuedCallerKey {
    #[cfg(test)]
    pub(crate) fn secret(&self) -> &str {
        &self.secret
    }

    #[cfg(test)]
    pub(crate) fn key_id(&self) -> Uuid {
        self.key_id
    }

    pub(crate) fn into_secret(self) -> (String, Uuid) {
        (self.secret, self.key_id)
    }
}

struct KeyRecord {
    key_id: Uuid,
    digest: [u8; 32],
    grant: CallerGrant,
    revoked: bool,
}

/// In-memory key registry. The secret is returned once and only its SHA-256
/// digest is retained; no secret is serialized or logged. Issuing a key for a
/// newer route generation retires that profile's earlier generations so a
/// rotated preview cannot dispatch new requests with an old secret.
#[derive(Default)]
pub(crate) struct CallerKeyStore {
    records: Mutex<Vec<KeyRecord>>,
}

impl CallerKeyStore {
    pub(crate) fn issue(&self, grant: CallerGrant) -> Result<IssuedCallerKey, GatewayError> {
        validate_grant(&grant)?;
        let mut bytes = [0_u8; 32];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| GatewayError::RandomUnavailable)?;
        let secret = URL_SAFE_NO_PAD.encode(bytes);
        bytes.fill(0);
        let digest: [u8; 32] = Sha256::digest(secret.as_bytes()).into();
        let key_id = Uuid::new_v4();
        let mut records = self.records.lock().map_err(|_| GatewayError::Io)?;
        for record in records.iter_mut() {
            if record.grant.profile_id == grant.profile_id
                && record.grant.route_revision != grant.route_revision
            {
                record.revoked = true;
            }
        }
        records.push(KeyRecord {
            key_id,
            digest,
            grant: grant.clone(),
            revoked: false,
        });
        Ok(IssuedCallerKey { secret, key_id })
    }

    fn authenticate(&self, secret: &str) -> Option<(Uuid, CallerGrant)> {
        if secret.is_empty() {
            return None;
        }
        let digest: [u8; 32] = Sha256::digest(secret.as_bytes()).into();
        let records = self.records.lock().ok()?;
        let mut matched = None;
        for record in records.iter() {
            let equal = record.digest.as_slice().ct_eq(digest.as_slice());
            if !record.revoked && bool::from(equal) {
                matched = Some((record.key_id, record.grant.clone()));
            }
        }
        matched
    }

    pub(crate) fn revoke(&self, key_id: Uuid) -> bool {
        let Ok(mut records) = self.records.lock() else {
            return false;
        };
        let mut revoked = false;
        for record in records.iter_mut() {
            if record.key_id == key_id {
                record.revoked = true;
                revoked = true;
            }
        }
        revoked
    }

    /// Re-checks revocation and the granted route revision immediately before
    /// a request is dispatched. A key revoked after authentication must not
    /// send a new request.
    fn is_dispatchable(&self, key_id: Uuid, route_revision: &str) -> bool {
        let Ok(records) = self.records.lock() else {
            return false;
        };
        records.iter().any(|record| {
            record.key_id == key_id
                && !record.revoked
                && record.grant.route_revision == route_revision
        })
    }
}

fn validate_grant(grant: &CallerGrant) -> Result<(), GatewayError> {
    if grant.profile_id.is_empty()
        || grant.profile_id.len() > 128
        || grant.route_revision.is_empty()
        || grant.route_revision.len() > 128
        || grant.models.is_empty()
        || grant.models.len() > 64
    {
        return Err(GatewayError::InvalidConfig);
    }
    if grant.models.iter().any(|model| {
        model.is_empty()
            || model.len() > 128
            || model
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
    }) {
        return Err(GatewayError::InvalidConfig);
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct GatewayConfig {
    upstream_base_url: Option<Url>,
    model_mappings: Vec<ModelMapping>,
    evidence_root: Option<PathBuf>,
    /// Private so only in-module tests can shorten the deadlines.
    first_event_timeout: Duration,
    stream_idle_timeout: Duration,
    total_timeout: Duration,
}

impl GatewayConfig {
    pub(crate) fn new(
        upstream_base_url: Option<Url>,
        evidence_root: Option<PathBuf>,
    ) -> Result<Self, GatewayError> {
        if let Some(url) = upstream_base_url.as_ref() {
            validate_upstream_url(url)?;
        }
        Ok(Self {
            upstream_base_url,
            model_mappings: Vec::new(),
            evidence_root,
            first_event_timeout: FIRST_EVENT_TIMEOUT,
            stream_idle_timeout: STREAM_IDLE_TIMEOUT,
            total_timeout: TOTAL_TIMEOUT,
        })
    }

    fn resolve(&self, profile: &str, alias: &str) -> Option<(&Url, &str)> {
        let base = self.upstream_base_url.as_ref()?;
        let mapping = self
            .model_mappings
            .iter()
            .find(|m| m.profile_id == profile && m.alias == alias)?;
        Some((base, &mapping.model))
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModelMapping {
    profile_id: String,
    alias: String,
    model: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GatewayConfigFile {
    schema_version: u32,
    upstream_base_url: String,
    #[serde(default)]
    model_mappings: Vec<ModelMapping>,
}

/// Load the optional managed-upstream configuration and locate the evidence
/// directory. A missing file is a valid "no managed upstream" state; malformed
/// or non-loopback configuration fails closed.
pub(crate) fn load_config(config_root: &Path) -> Result<GatewayConfig, GatewayError> {
    let dir = config_root.join(CONFIG_DIR);
    let evidence_root = Some(dir.join("evidence"));
    let path = dir.join(CONFIG_FILE);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return GatewayConfig::new(None, evidence_root)
        }
        Err(_) => return Err(GatewayError::Io),
    };
    let file: GatewayConfigFile =
        serde_json::from_slice(&bytes).map_err(|_| GatewayError::InvalidConfig)?;
    if file.schema_version != SCHEMA_VERSION {
        return Err(GatewayError::InvalidConfig);
    }
    let upstream = if file.upstream_base_url.trim().is_empty() {
        None
    } else {
        Some(Url::parse(file.upstream_base_url.trim()).map_err(|_| GatewayError::InvalidConfig)?)
    };
    let mut config = GatewayConfig::new(upstream, evidence_root)?;
    // A legacy endpoint alone grants no implicit pass-through, even when
    // the local alias happens to match a provider's model identifier.
    let mut seen = std::collections::HashSet::new();
    for entry in &file.model_mappings {
        if config.upstream_base_url.is_none()
            || !seen.insert((&entry.profile_id, &entry.alias))
            || [&entry.profile_id, &entry.alias, &entry.model]
                .iter()
                .any(|s| {
                    s.is_empty()
                        || s.len() > 128
                        || s.chars().any(|c| c.is_control() || c.is_whitespace())
                })
        {
            return Err(GatewayError::InvalidConfig);
        }
    }
    config.model_mappings = file.model_mappings;
    Ok(config)
}

fn validate_upstream_url(url: &Url) -> Result<(), GatewayError> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(GatewayError::InvalidConfig);
    }
    match url.host().ok_or(GatewayError::InvalidConfig)? {
        Host::Domain(domain) if domain.eq_ignore_ascii_case("localhost") => Ok(()),
        Host::Ipv4(ip) if ip.is_loopback() => Ok(()),
        Host::Ipv6(ip) if ip.is_loopback() => Ok(()),
        _ => Err(GatewayError::InvalidConfig),
    }
}

fn upstream_endpoint(base: &Url, suffix: &str) -> Result<Url, GatewayError> {
    let joined = format!(
        "{}/{}",
        base.as_str().trim_end_matches('/'),
        suffix.trim_start_matches('/')
    );
    let url = Url::parse(&joined).map_err(|_| GatewayError::InvalidConfig)?;
    validate_upstream_url(&url)?;
    Ok(url)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AttemptEvidence<'a> {
    schema_version: u32,
    phase: &'a str,
    request_id: &'a str,
    recorded_at: String,
    profile_id: Option<&'a str>,
    caller_key_id: Option<String>,
    grant_revision: Option<&'a str>,
    /// Alias supplied by the caller; never the actual upstream model identity.
    requested_model: Option<&'a str>,
    /// Actual upstream model ID, only after linked evidence confirms it.
    upstream_model_id: Option<&'a str>,
    outcome: Option<&'a str>,
    http_status: Option<u16>,
    attempt_count: u32,
    delivery: Option<&'a str>,
    timeout_phase: Option<&'a str>,
    stream: Option<bool>,
    channel: Option<String>,
    /// Reserved for independently linked evidence, never a response self-report.
    backend_request_id: Option<String>,
    /// Downstream reference only when its provenance is independently known.
    upstream_request_id: Option<String>,
}

impl AttemptEvidence<'_> {
    fn result<'a>(
        request_id: &'a str,
        outcome: &'a str,
        http_status: Option<u16>,
        attempt_count: u32,
    ) -> AttemptEvidence<'a> {
        AttemptEvidence {
            schema_version: SCHEMA_VERSION,
            phase: "result",
            request_id,
            recorded_at: Utc::now().to_rfc3339(),
            profile_id: None,
            caller_key_id: None,
            grant_revision: None,
            requested_model: None,
            upstream_model_id: None,
            outcome: Some(outcome),
            http_status,
            attempt_count,
            delivery: None,
            timeout_phase: None,
            stream: None,
            channel: None,
            backend_request_id: None,
            upstream_request_id: None,
        }
    }
}

struct EvidenceWriter {
    root: Option<PathBuf>,
    lock: Mutex<()>,
}

impl EvidenceWriter {
    fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            lock: Mutex::new(()),
        }
    }

    fn record(&self, evidence: &AttemptEvidence<'_>) {
        let Some(root) = self.root.as_ref() else {
            return;
        };
        let Ok(_guard) = self.lock.lock() else {
            log::warn!("[AgentGateway] evidence lock poisoned");
            return;
        };
        if fs::create_dir_all(root).is_err() {
            log::warn!("[AgentGateway] evidence directory unavailable");
            return;
        }
        let path = root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        #[allow(unused_mut)]
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let Ok(mut file) = options.open(path) else {
            log::warn!("[AgentGateway] evidence file unavailable");
            return;
        };
        let Ok(line) = serde_json::to_string(evidence) else {
            return;
        };
        if let Err(error) = writeln!(file, "{line}") {
            log::warn!("[AgentGateway] evidence append failed: {error}");
        }
    }
}

#[derive(Clone)]
struct GatewayState {
    keys: Arc<CallerKeyStore>,
    client: reqwest::Client,
    config: GatewayConfig,
    evidence: Arc<EvidenceWriter>,
}

pub(crate) struct AgentGateway {
    #[cfg(test)]
    addr: SocketAddr,
    keys: Arc<CallerKeyStore>,
    shutdown: Mutex<Option<oneshot::Sender<()>>>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl AgentGateway {
    pub(crate) async fn start_default(config_root: &Path) -> Result<Arc<Self>, GatewayError> {
        let config = load_config(config_root)?;
        Self::start(config, GATEWAY_ADDR).await
    }

    pub(crate) async fn start(
        config: GatewayConfig,
        addr: &str,
    ) -> Result<Arc<Self>, GatewayError> {
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|_| GatewayError::PortConflict)?;
        let addr = listener.local_addr().map_err(|_| GatewayError::Io)?;
        let keys = Arc::new(CallerKeyStore::default());
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| GatewayError::InvalidConfig)?;
        let state = GatewayState {
            keys: keys.clone(),
            client,
            evidence: Arc::new(EvidenceWriter::new(config.evidence_root.clone())),
            config,
        };
        let app = Router::new()
            .route("/v1/chat/completions", post(chat_completions))
            .route("/v1/models", get(models))
            .fallback(unsupported_protocol)
            .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
            .with_state(state);
        log::info!("[AgentGateway] listening on {addr}");
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = shutdown_rx.await;
                })
                .await;
        });
        Ok(Arc::new(Self {
            #[cfg(test)]
            addr,
            keys,
            shutdown: Mutex::new(Some(shutdown_tx)),
            task: Mutex::new(Some(task)),
        }))
    }

    #[cfg(test)]
    pub(crate) fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub(crate) fn issue(&self, grant: CallerGrant) -> Result<IssuedCallerKey, GatewayError> {
        self.keys.issue(grant)
    }

    pub(crate) fn revoke(&self, key_id: Uuid) -> bool {
        self.keys.revoke(key_id)
    }
}

impl Drop for AgentGateway {
    fn drop(&mut self) {
        if let Ok(mut shutdown) = self.shutdown.lock() {
            if let Some(sender) = shutdown.take() {
                let _ = sender.send(());
            }
        }
        if let Ok(mut task) = self.task.lock() {
            if let Some(task) = task.take() {
                task.abort();
            }
        }
    }
}

async fn unsupported_protocol(State(state): State<GatewayState>, request: Request) -> Response {
    let path = request.uri().path();
    if path != "/v1" && !path.starts_with("/v1/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let request_id = Uuid::new_v4().to_string();
    let evidence = AttemptEvidence::result(
        &request_id,
        "rejected_protocol",
        Some(StatusCode::BAD_REQUEST.as_u16()),
        0,
    );
    state.evidence.record(&evidence);
    error_response(
        StatusCode::BAD_REQUEST,
        "unsupported_protocol",
        "This API protocol is not supported by the managed gateway.",
        &request_id,
    )
}

async fn chat_completions(State(state): State<GatewayState>, request: Request) -> Response {
    // The absolute lifetime starts with the request headers: reading the body,
    // contacting the upstream, streaming, and writing the response all share it.
    let deadline = tokio::time::Instant::now() + state.config.total_timeout;
    let request_id = Uuid::new_v4().to_string();
    let (parts, body) = request.into_parts();
    let headers = parts.headers;
    let body = match read_request_body(&headers, body, deadline).await {
        Ok(body) => body,
        Err(BodyRejected::Timeout) => {
            let mut evidence = AttemptEvidence::result(
                &request_id,
                "timeout",
                Some(StatusCode::GATEWAY_TIMEOUT.as_u16()),
                0,
            );
            evidence.delivery = Some("not_sent");
            evidence.timeout_phase = Some("total");
            state.evidence.record(&evidence);
            return error_response_with_type(
                StatusCode::GATEWAY_TIMEOUT,
                "api_error",
                "request_timeout",
                "The request body was not received before the deadline.",
                &request_id,
            );
        }
        Err(BodyRejected::TooLarge) => {
            let evidence = AttemptEvidence::result(
                &request_id,
                "rejected_body",
                Some(StatusCode::PAYLOAD_TOO_LARGE.as_u16()),
                0,
            );
            state.evidence.record(&evidence);
            return error_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                "request_body_too_large",
                "The request body is larger than the gateway accepts.",
                &request_id,
            );
        }
        Err(BodyRejected::Closed) => {
            let evidence = AttemptEvidence::result(
                &request_id,
                "rejected_body",
                Some(StatusCode::BAD_REQUEST.as_u16()),
                0,
            );
            state.evidence.record(&evidence);
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "The request body could not be read.",
                &request_id,
            );
        }
    };
    let auth = authenticate(&state.keys, &headers);
    let (key_id, grant) = match auth {
        Some(auth) => auth,
        None => {
            let requested = requested_model(&body);
            let mut evidence = AttemptEvidence::result(
                &request_id,
                "rejected_auth",
                Some(StatusCode::UNAUTHORIZED.as_u16()),
                0,
            );
            evidence.requested_model = requested.as_deref();
            state.evidence.record(&evidence);
            return error_response_with_type(
                StatusCode::UNAUTHORIZED,
                "authentication_error",
                "invalid_caller_key",
                "A valid caller key is required.",
                &request_id,
            );
        }
    };

    let mut payload: Value = match serde_json::from_slice(&body) {
        Ok(payload) => payload,
        Err(_) => {
            let mut evidence = AttemptEvidence::result(
                &request_id,
                "rejected_body",
                Some(StatusCode::BAD_REQUEST.as_u16()),
                0,
            );
            evidence.profile_id = Some(&grant.profile_id);
            evidence.caller_key_id = Some(key_id.to_string());
            evidence.grant_revision = Some(&grant.route_revision);
            state.evidence.record(&evidence);
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "The request body must be a JSON object.",
                &request_id,
            );
        }
    };
    let Some(alias) = payload.get("model").and_then(Value::as_str) else {
        let mut evidence = AttemptEvidence::result(
            &request_id,
            "rejected_model",
            Some(StatusCode::BAD_REQUEST.as_u16()),
            0,
        );
        evidence.profile_id = Some(&grant.profile_id);
        evidence.caller_key_id = Some(key_id.to_string());
        evidence.grant_revision = Some(&grant.route_revision);
        state.evidence.record(&evidence);
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "The request body must name a model.",
            &request_id,
        );
    };
    let Some(model) = grant
        .models
        .iter()
        .find(|granted| *granted == alias)
        .map(String::as_str)
    else {
        let mut evidence = AttemptEvidence::result(
            &request_id,
            "rejected_model",
            Some(StatusCode::FORBIDDEN.as_u16()),
            0,
        );
        evidence.profile_id = Some(&grant.profile_id);
        evidence.caller_key_id = Some(key_id.to_string());
        evidence.grant_revision = Some(&grant.route_revision);
        evidence.requested_model = Some(alias);
        state.evidence.record(&evidence);
        return error_response(
            StatusCode::FORBIDDEN,
            "scope_denied",
            "The caller key is not granted this model.",
            &request_id,
        );
    };

    let stream = payload.get("stream").and_then(Value::as_bool);
    let Some((base, upstream_model)) = state.config.resolve(&grant.profile_id, model) else {
        let mut evidence = AttemptEvidence::result(
            &request_id,
            "upstream_unavailable",
            Some(StatusCode::SERVICE_UNAVAILABLE.as_u16()),
            0,
        );
        evidence.delivery = Some("not_sent");
        evidence.profile_id = Some(&grant.profile_id);
        evidence.caller_key_id = Some(key_id.to_string());
        evidence.grant_revision = Some(&grant.route_revision);
        evidence.requested_model = Some(model);
        evidence.stream = stream;
        state.evidence.record(&evidence);
        return error_response_with_type(
            StatusCode::SERVICE_UNAVAILABLE,
            "api_error",
            "backend_unavailable",
            "No upstream is configured for this profile and model.",
            &request_id,
        );
    };
    let endpoint = match upstream_endpoint(base, "chat/completions") {
        Ok(endpoint) => endpoint,
        Err(_) => {
            return error_response_with_type(
                StatusCode::SERVICE_UNAVAILABLE,
                "api_error",
                "backend_unavailable",
                "The managed upstream configuration is invalid.",
                &request_id,
            )
        }
    };

    // Serialize the same parsed object we authorized, with only the model
    // replaced. Diagnostics retain the alias, never a guessed actual model.
    payload["model"] = Value::String(upstream_model.to_owned());
    if !state.keys.is_dispatchable(key_id, &grant.route_revision) {
        let mut evidence = AttemptEvidence::result(
            &request_id,
            "rejected_auth",
            Some(StatusCode::UNAUTHORIZED.as_u16()),
            0,
        );
        evidence.profile_id = Some(&grant.profile_id);
        evidence.caller_key_id = Some(key_id.to_string());
        evidence.grant_revision = Some(&grant.route_revision);
        evidence.requested_model = Some(model);
        evidence.stream = stream;
        state.evidence.record(&evidence);
        return error_response_with_type(
            StatusCode::UNAUTHORIZED,
            "authentication_error",
            "invalid_caller_key",
            "The caller key is no longer valid.",
            &request_id,
        );
    }

    let mut intent = AttemptEvidence::result(&request_id, "forwarding", None, 1);
    intent.phase = "intent";
    intent.profile_id = Some(&grant.profile_id);
    intent.caller_key_id = Some(key_id.to_string());
    intent.grant_revision = Some(&grant.route_revision);
    intent.requested_model = Some(model);
    intent.delivery = Some("pending");
    intent.stream = stream;
    state.evidence.record(&intent);

    let mut request = state
        .client
        .post(endpoint)
        .header(header::CONTENT_TYPE, "application/json")
        .header(REQUEST_ID_HEADER, &request_id)
        .json(&payload);
    if let Some(accept) = headers.get(header::ACCEPT) {
        request = request.header(header::ACCEPT, accept);
    }

    // The first-event window starts when the request is submitted, and it can
    // never extend the absolute deadline that started at the request headers.
    let first_event_deadline =
        (tokio::time::Instant::now() + state.config.first_event_timeout).min(deadline);
    let response = match tokio::time::timeout_at(first_event_deadline, request.send()).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => {
            log::warn!("[AgentGateway] upstream request failed: {error}");
            let not_sent = error.is_connect();
            let (response_status, code, message) = if not_sent {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "backend_unavailable",
                    "The managed upstream is not accepting requests.",
                )
            } else {
                (
                    StatusCode::BAD_GATEWAY,
                    "upstream_outcome_unknown",
                    "The managed upstream did not accept the request.",
                )
            };
            let mut evidence = AttemptEvidence::result(
                &request_id,
                if not_sent {
                    "upstream_unavailable"
                } else {
                    "unknown"
                },
                Some(response_status.as_u16()),
                1,
            );
            evidence.profile_id = Some(&grant.profile_id);
            evidence.caller_key_id = Some(key_id.to_string());
            evidence.grant_revision = Some(&grant.route_revision);
            evidence.requested_model = Some(model);
            evidence.delivery = Some(if not_sent { "not_sent" } else { "unknown" });
            evidence.stream = stream;
            state.evidence.record(&evidence);
            return error_response_with_type(
                response_status,
                "api_error",
                code,
                message,
                &request_id,
            );
        }
        Err(_) => {
            return first_event_timeout_response(
                &state,
                TimedOutRequest {
                    request_id: &request_id,
                    grant: &grant,
                    key_id,
                    model,
                    stream,
                    timeout_phase: deadline_phase(first_event_deadline, deadline),
                },
            )
        }
    };

    let status = response.status();
    let content_type = response.headers().get(header::CONTENT_TYPE).cloned();
    let cache_control = response.headers().get(header::CACHE_CONTROL).cloned();

    if !status.is_success() {
        let mut evidence =
            AttemptEvidence::result(&request_id, "upstream_error", Some(status.as_u16()), 1);
        evidence.profile_id = Some(&grant.profile_id);
        evidence.caller_key_id = Some(key_id.to_string());
        evidence.grant_revision = Some(&grant.route_revision);
        evidence.requested_model = Some(model);
        evidence.delivery = Some("started");
        evidence.stream = stream;
        state.evidence.record(&evidence);

        let retry_after = if status == StatusCode::TOO_MANY_REQUESTS {
            let mut values = response.headers().get_all(header::RETRY_AFTER).iter();
            match (values.next(), values.next()) {
                (Some(value), None) if valid_retry_after(value) => Some(value.clone()),
                _ => None,
            }
        } else {
            None
        };
        let (safe_status, error_type, code, message) = match status {
            StatusCode::TOO_MANY_REQUESTS => (
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limit_error",
                "rate_limited",
                "The managed upstream rate-limited the request.",
            ),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => (
                StatusCode::BAD_GATEWAY,
                "api_error",
                "upstream_auth_failed",
                "The managed upstream rejected its authentication.",
            ),
            _ => (
                StatusCode::BAD_GATEWAY,
                "api_error",
                "upstream_rejected",
                "The managed upstream rejected the request.",
            ),
        };
        let mut safe_response =
            error_response_with_type(safe_status, error_type, code, message, &request_id);
        if let Some(retry_after) = retry_after {
            safe_response
                .headers_mut()
                .insert(header::RETRY_AFTER, retry_after);
        }
        return safe_response;
    }

    // Commit a 2xx only after the first deliverable event: a qualifying SSE
    // event for streaming requests, or a complete valid JSON body otherwise.
    let mut body_stream = Box::pin(response.bytes_stream());
    let first_event =
        match wait_for_first_event(&mut body_stream, first_event_deadline, stream == Some(true))
            .await
        {
            FirstEvent::Ready(buffer) => buffer,
            FirstEvent::TimedOut => {
                return first_event_timeout_response(
                    &state,
                    TimedOutRequest {
                        request_id: &request_id,
                        grant: &grant,
                        key_id,
                        model,
                        stream,
                        timeout_phase: deadline_phase(first_event_deadline, deadline),
                    },
                )
            }
            FirstEvent::Overflow => {
                log::warn!("[AgentGateway] upstream sent an over-limit response before delivery");
                let mut evidence = AttemptEvidence::result(
                    &request_id,
                    "stream_overflow",
                    Some(StatusCode::BAD_GATEWAY.as_u16()),
                    1,
                );
                evidence.profile_id = Some(&grant.profile_id);
                evidence.caller_key_id = Some(key_id.to_string());
                evidence.grant_revision = Some(&grant.route_revision);
                evidence.requested_model = Some(model);
                evidence.delivery = Some("possibly_sent");
                evidence.stream = stream;
                state.evidence.record(&evidence);
                return error_response_with_type(
                    StatusCode::BAD_GATEWAY,
                    "api_error",
                    "upstream_outcome_unknown",
                    "The managed upstream sent a response the gateway cannot buffer.",
                    &request_id,
                );
            }
            FirstEvent::Closed | FirstEvent::Failed => {
                let mut evidence = AttemptEvidence::result(
                    &request_id,
                    "unknown",
                    Some(StatusCode::BAD_GATEWAY.as_u16()),
                    1,
                );
                evidence.profile_id = Some(&grant.profile_id);
                evidence.caller_key_id = Some(key_id.to_string());
                evidence.grant_revision = Some(&grant.route_revision);
                evidence.requested_model = Some(model);
                evidence.delivery = Some("possibly_sent");
                evidence.stream = stream;
                state.evidence.record(&evidence);
                return error_response_with_type(
                    StatusCode::BAD_GATEWAY,
                    "api_error",
                    "upstream_outcome_unknown",
                    "The managed upstream connection ended before a response was available.",
                    &request_id,
                );
            }
        };

    let mut evidence = AttemptEvidence::result(&request_id, "forwarded", Some(status.as_u16()), 1);
    evidence.profile_id = Some(&grant.profile_id);
    evidence.caller_key_id = Some(key_id.to_string());
    evidence.grant_revision = Some(&grant.route_revision);
    evidence.requested_model = Some(model);
    evidence.delivery = Some("started");
    evidence.stream = stream;
    state.evidence.record(&evidence);
    let initial_terminal = stream == Some(true) && sse_body_has_terminal(&first_event);

    let rest: Pin<Box<dyn futures::Stream<Item = Result<Bytes, io::Error>> + Send>> =
        if stream == Some(true) {
            Box::pin(sse_relay(
                body_stream,
                deadline,
                state.config.stream_idle_timeout,
                initial_terminal,
                RelayEvidence {
                    writer: state.evidence.clone(),
                    request_id: request_id.clone(),
                    profile_id: grant.profile_id.clone(),
                    caller_key_id: key_id.to_string(),
                    grant_revision: grant.route_revision.clone(),
                    requested_model: model.to_string(),
                    stream,
                },
                status.as_u16(),
            ))
        } else {
            // A non-stream body is fully buffered before delivery, so the tail
            // is empty: the absolute deadline already covered every byte.
            Box::pin(futures::stream::empty())
        };
    let body =
        futures::stream::once(async move { Ok::<Bytes, io::Error>(first_event) }).chain(rest);
    upstream_response(
        status,
        content_type,
        cache_control,
        request_id,
        Body::from_stream(body),
    )
}

/// Request-body read outcome. The read is bounded by the absolute deadline
/// and by `MAX_BODY_BYTES`, and no upstream attempt happens on any failure.
enum BodyRejected {
    Timeout,
    TooLarge,
    Closed,
}

/// Buffers at most `MAX_BODY_BYTES` and gives up at the absolute deadline,
/// which started before the first body byte was read.
async fn read_request_body(
    headers: &HeaderMap,
    body: Body,
    deadline: tokio::time::Instant,
) -> Result<Bytes, BodyRejected> {
    if headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|length| length > MAX_BODY_BYTES as u64)
    {
        return Err(BodyRejected::TooLarge);
    }
    let mut stream = body.into_data_stream();
    let mut buffer = bytes::BytesMut::new();
    loop {
        match tokio::time::timeout_at(deadline, stream.next()).await {
            Err(_) => return Err(BodyRejected::Timeout),
            Ok(None) => return Ok(buffer.freeze()),
            Ok(Some(Err(_))) => return Err(BodyRejected::Closed),
            Ok(Some(Ok(chunk))) => {
                if buffer.len() + chunk.len() > MAX_BODY_BYTES {
                    return Err(BodyRejected::TooLarge);
                }
                buffer.extend_from_slice(&chunk);
            }
        }
    }
}

/// The total deadline wins whenever it coincides with another deadline.
fn deadline_phase(reached: tokio::time::Instant, total: tokio::time::Instant) -> &'static str {
    if reached >= total {
        "total"
    } else {
        "first_event"
    }
}

enum FirstEvent {
    Ready(Bytes),
    TimedOut,
    Overflow,
    Closed,
    Failed,
}

/// Waits for the first deliverable byte under `deadline`, buffering at most
/// `MAX_BUFFERED_EVENT_BYTES`. Streaming progress is scanned incrementally, so
/// a run of heartbeats or role-only frames neither satisfies the deadline nor
/// grows gateway memory without bound.
async fn wait_for_first_event(
    body: &mut (impl futures::Stream<Item = Result<Bytes, reqwest::Error>> + Unpin),
    deadline: tokio::time::Instant,
    streaming: bool,
) -> FirstEvent {
    let mut buffer = bytes::BytesMut::new();
    let mut scanned = 0_usize;
    loop {
        match tokio::time::timeout_at(deadline, body.next()).await {
            Err(_) => return FirstEvent::TimedOut,
            Ok(None) => {
                if !streaming && is_complete_chat_completion(&buffer) {
                    return FirstEvent::Ready(buffer.freeze());
                }
                return FirstEvent::Closed;
            }
            Ok(Some(Err(error))) => {
                log::warn!("[AgentGateway] upstream body failed before delivery: {error}");
                return FirstEvent::Failed;
            }
            Ok(Some(Ok(chunk))) => {
                if chunk.is_empty() {
                    continue;
                }
                buffer.extend_from_slice(&chunk);
                if streaming {
                    let mut deliverable = false;
                    while let Some((end, event)) = next_sse_event(&buffer, scanned) {
                        scanned = end;
                        if sse_event_is_deliverable(event) {
                            deliverable = true;
                            break;
                        }
                    }
                    if deliverable {
                        return FirstEvent::Ready(buffer.freeze());
                    }
                }
                if buffer.len() > MAX_BUFFERED_EVENT_BYTES {
                    return FirstEvent::Overflow;
                }
            }
        }
    }
}

/// Terminal states of one relayed response body. Each one is appended to the
/// evidence log at most once and only when it is observable.
enum RelayOutcome {
    Completed,
    Interrupted,
    Overflow,
    IdleTimeout,
    TotalTimeout,
}

impl RelayOutcome {
    fn fields(&self) -> (&'static str, &'static str, Option<&'static str>) {
        match self {
            Self::Completed => ("completed", "completed", None),
            Self::Interrupted => ("stream_interrupted", "interrupted", None),
            Self::Overflow => ("stream_overflow", "interrupted", None),
            Self::IdleTimeout => ("timeout", "interrupted", Some("stream_idle")),
            Self::TotalTimeout => ("timeout", "interrupted", Some("total")),
        }
    }
}

/// Owned copy of the attribution already attached to the `forwarded` row, so a
/// terminal row can be appended without borrowing per-request state.
struct RelayEvidence {
    writer: Arc<EvidenceWriter>,
    request_id: String,
    profile_id: String,
    caller_key_id: String,
    grant_revision: String,
    requested_model: String,
    stream: Option<bool>,
}

impl RelayEvidence {
    fn record(&self, outcome: &str, delivery: &str, timeout_phase: Option<&str>, http_status: u16) {
        let mut evidence = AttemptEvidence::result(&self.request_id, outcome, Some(http_status), 1);
        evidence.profile_id = Some(&self.profile_id);
        evidence.caller_key_id = Some(self.caller_key_id.clone());
        evidence.grant_revision = Some(&self.grant_revision);
        evidence.requested_model = Some(&self.requested_model);
        evidence.delivery = Some(delivery);
        evidence.timeout_phase = timeout_phase;
        evidence.stream = self.stream;
        // Terminal rows carry state only: never upstream body, error text, or URL.
        self.writer.record(&evidence);
    }
}

/// Relayed SSE body. Bytes are forwarded verbatim; a bounded side buffer only
/// tracks semantic progress and the terminal `[DONE]`.
struct SseRelay {
    inner: Pin<Box<dyn futures::Stream<Item = Result<Bytes, reqwest::Error>> + Send>>,
    pending: bytes::BytesMut,
    idle_timeout: Duration,
    idle_deadline: tokio::time::Instant,
    deadline: tokio::time::Instant,
    terminal: bool,
    finished: bool,
    status: u16,
    evidence: RelayEvidence,
}

impl SseRelay {
    /// Returns `true` when the peer exceeded the per-event buffer cap.
    fn observe(&mut self, chunk: &[u8]) -> bool {
        self.pending.extend_from_slice(chunk);
        let scan = scan_sse_events(&self.pending);
        if scan.consumed > 0 {
            self.pending.advance(scan.consumed);
        }
        if scan.terminal {
            self.terminal = true;
        }
        if scan.progressed || scan.terminal {
            self.idle_deadline = tokio::time::Instant::now() + self.idle_timeout;
        }
        scan.overflow || self.pending.len() > MAX_BUFFERED_EVENT_BYTES
    }

    fn finish(&mut self, outcome: RelayOutcome) {
        if self.finished {
            return;
        }
        self.finished = true;
        let (name, delivery, phase) = outcome.fields();
        self.evidence.record(name, delivery, phase, self.status);
    }
}

impl Drop for SseRelay {
    /// A body dropped before any terminal state means the caller went away.
    /// The guard records that fact, and dropping the inner stream releases the
    /// upstream connection. No plaintext is recorded.
    fn drop(&mut self) {
        if !self.finished {
            self.finished = true;
            self.evidence
                .record("client_cancelled", "cancelled", None, self.status);
        }
    }
}

fn sse_relay(
    stream: Pin<Box<dyn futures::Stream<Item = Result<Bytes, reqwest::Error>> + Send>>,
    deadline: tokio::time::Instant,
    idle_timeout: Duration,
    initial_terminal: bool,
    evidence: RelayEvidence,
    status: u16,
) -> impl futures::Stream<Item = Result<Bytes, io::Error>> {
    let state = SseRelay {
        inner: stream,
        pending: bytes::BytesMut::new(),
        idle_timeout,
        idle_deadline: tokio::time::Instant::now() + idle_timeout,
        deadline,
        terminal: initial_terminal,
        finished: false,
        status,
        evidence,
    };
    futures::stream::unfold(state, |mut state| async move {
        loop {
            if state.finished {
                return None;
            }
            let now = tokio::time::Instant::now();
            if now >= state.deadline {
                let error = deadline_failure(&mut state, true);
                return Some((Err(error), state));
            }
            // Once `[DONE]` is relayed, only trailing bytes may follow and the
            // absolute deadline is the sole remaining bound.
            let limit = if state.terminal {
                state.deadline
            } else {
                state.idle_deadline.min(state.deadline)
            };
            if now >= limit {
                let total = limit == state.deadline;
                let error = deadline_failure(&mut state, total);
                return Some((Err(error), state));
            }
            match tokio::time::timeout_at(limit, state.inner.next()).await {
                Err(_) => {
                    let total = limit == state.deadline;
                    let error = deadline_failure(&mut state, total);
                    return Some((Err(error), state));
                }
                Ok(None) => {
                    if state.terminal {
                        state.finish(RelayOutcome::Completed);
                        return None;
                    }
                    state.finish(RelayOutcome::Interrupted);
                    return Some((
                        Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "stream_interrupted",
                        )),
                        state,
                    ));
                }
                Ok(Some(Err(_))) => {
                    log::warn!("[AgentGateway] upstream stream ended before completion");
                    state.finish(RelayOutcome::Interrupted);
                    return Some((Err(io::Error::other("stream_interrupted")), state));
                }
                Ok(Some(Ok(chunk))) => {
                    if chunk.is_empty() {
                        continue;
                    }
                    if state.observe(&chunk) {
                        state.finish(RelayOutcome::Overflow);
                        return Some((Err(io::Error::other("stream_event_too_large")), state));
                    }
                    return Some((Ok(chunk), state));
                }
            }
        }
    })
}

/// Accepts the two legal `Retry-After` forms: decimal delay seconds or an
/// IMF-fixdate. The date must round-trip exactly so sloppy abbreviations do
/// not pass as a verifiable hint.
fn valid_retry_after(value: &HeaderValue) -> bool {
    let Ok(text) = value.to_str() else {
        return false;
    };
    if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }
    chrono::NaiveDateTime::parse_from_str(text, "%a, %d %b %Y %H:%M:%S GMT")
        .is_ok_and(|parsed| parsed.format("%a, %d %b %Y %H:%M:%S GMT").to_string() == text)
}

fn deadline_failure(state: &mut SseRelay, total: bool) -> io::Error {
    if total {
        state.finish(RelayOutcome::TotalTimeout);
        io::Error::new(io::ErrorKind::TimedOut, "upstream_total_deadline_exceeded")
    } else {
        state.finish(RelayOutcome::IdleTimeout);
        io::Error::new(io::ErrorKind::TimedOut, "upstream_stream_idle")
    }
}

struct SseScan {
    consumed: usize,
    progressed: bool,
    terminal: bool,
    overflow: bool,
}

/// Scans only complete events; a trailing partial event stays buffered.
fn scan_sse_events(buffer: &[u8]) -> SseScan {
    let mut consumed = 0;
    let mut progressed = false;
    let mut terminal = false;
    while let Some((end, event)) = next_sse_event(buffer, consumed) {
        if sse_event_is_terminal(event) {
            terminal = true;
            progressed = true;
        } else if sse_event_is_deliverable(event) {
            progressed = true;
        }
        consumed = end;
    }
    SseScan {
        consumed,
        progressed,
        terminal,
        overflow: buffer.len() - consumed > MAX_BUFFERED_EVENT_BYTES,
    }
}

fn is_complete_chat_completion(buffer: &[u8]) -> bool {
    matches!(
        serde_json::from_slice::<Value>(buffer),
        Ok(Value::Object(_))
    )
}

fn next_sse_event(buffer: &[u8], start: usize) -> Option<(usize, &[u8])> {
    let mut cursor = start;
    let mut line_start = start;
    while cursor < buffer.len() {
        let (line_end, next) = match buffer[cursor] {
            b'\n' => (cursor, cursor + 1),
            b'\r' => {
                if cursor + 1 >= buffer.len() {
                    return None;
                }
                if buffer[cursor + 1] == b'\n' {
                    (cursor, cursor + 2)
                } else {
                    (cursor, cursor + 1)
                }
            }
            _ => {
                cursor += 1;
                continue;
            }
        };
        if line_end == line_start {
            return Some((next, &buffer[start..next]));
        }
        cursor = next;
        line_start = next;
    }
    None
}

fn sse_event_is_deliverable(event: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(event) else {
        return false;
    };
    let mut data = String::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some(value) = line.strip_prefix("data:") else {
            continue;
        };
        let value = value.strip_prefix(' ').unwrap_or(value);
        if !data.is_empty() {
            data.push('\n');
        }
        data.push_str(value);
    }
    if data.trim() == "[DONE]" {
        return true;
    }
    let Ok(value) = serde_json::from_str::<Value>(&data) else {
        return false;
    };
    json_event_is_deliverable(&value)
}

fn sse_event_is_terminal(event: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(event) else {
        return false;
    };
    let mut data = String::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some(value) = line.strip_prefix("data:") else {
            continue;
        };
        if !data.is_empty() {
            data.push('\n');
        }
        data.push_str(value.strip_prefix(' ').unwrap_or(value));
    }
    data.trim() == "[DONE]"
}

fn sse_body_has_terminal(buffer: &[u8]) -> bool {
    let mut start = 0;
    while let Some((end, event)) = next_sse_event(buffer, start) {
        if sse_event_is_terminal(event) {
            return true;
        }
        start = end;
    }
    false
}

fn json_event_is_deliverable(value: &Value) -> bool {
    if value.get("error").is_some_and(|error| !error.is_null()) {
        return true;
    }
    let Some(choices) = value.get("choices").and_then(Value::as_array) else {
        return false;
    };
    choices.iter().any(|choice| {
        if choice
            .get("finish_reason")
            .is_some_and(|reason| !reason.is_null())
        {
            return true;
        }
        choice
            .get("delta")
            .or_else(|| choice.get("message"))
            .is_some_and(delta_has_deliverable_content)
    })
}

fn delta_has_deliverable_content(delta: &Value) -> bool {
    ["content", "reasoning_content", "reasoning"]
        .iter()
        .any(|field| {
            delta
                .get(field)
                .and_then(Value::as_str)
                .is_some_and(|text| !text.is_empty())
        })
        || delta
            .get("tool_calls")
            .and_then(Value::as_array)
            .is_some_and(|calls| !calls.is_empty())
        || delta
            .get("function_call")
            .is_some_and(|call| !call.is_null())
}

struct TimedOutRequest<'a> {
    request_id: &'a str,
    grant: &'a CallerGrant,
    key_id: Uuid,
    model: &'a str,
    stream: Option<bool>,
    timeout_phase: &'a str,
}

fn first_event_timeout_response(state: &GatewayState, timed_out: TimedOutRequest<'_>) -> Response {
    let TimedOutRequest {
        request_id,
        grant,
        key_id,
        model,
        stream,
        timeout_phase,
    } = timed_out;
    log::warn!("[AgentGateway] upstream response deadline exceeded");
    let mut evidence = AttemptEvidence::result(
        request_id,
        "unknown",
        Some(StatusCode::GATEWAY_TIMEOUT.as_u16()),
        1,
    );
    evidence.profile_id = Some(&grant.profile_id);
    evidence.caller_key_id = Some(key_id.to_string());
    evidence.grant_revision = Some(&grant.route_revision);
    evidence.requested_model = Some(model);
    evidence.delivery = Some("possibly_sent");
    evidence.timeout_phase = Some(timeout_phase);
    evidence.stream = stream;
    state.evidence.record(&evidence);
    error_response_with_type(
        StatusCode::GATEWAY_TIMEOUT,
        "api_error",
        "upstream_outcome_unknown",
        "The managed upstream did not deliver a response before its deadline.",
        request_id,
    )
}

fn upstream_response(
    status: StatusCode,
    content_type: Option<HeaderValue>,
    cache_control: Option<HeaderValue>,
    request_id: String,
    body: Body,
) -> Response {
    let mut builder = Response::builder().status(status);
    if let Some(value) = content_type {
        builder = builder.header(header::CONTENT_TYPE, value);
    }
    if let Some(value) = cache_control {
        builder = builder.header(header::CACHE_CONTROL, value);
    }
    builder
        .header(REQUEST_ID_HEADER, request_id)
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn models(State(state): State<GatewayState>, headers: HeaderMap) -> Response {
    let request_id = Uuid::new_v4().to_string();
    let Some((key_id, grant)) = authenticate(&state.keys, &headers) else {
        let evidence = AttemptEvidence::result(
            &request_id,
            "rejected_auth",
            Some(StatusCode::UNAUTHORIZED.as_u16()),
            0,
        );
        state.evidence.record(&evidence);
        return error_response_with_type(
            StatusCode::UNAUTHORIZED,
            "authentication_error",
            "invalid_caller_key",
            "A valid caller key is required.",
            &request_id,
        );
    };
    let mut evidence = AttemptEvidence::result(
        &request_id,
        "models_listed",
        Some(StatusCode::OK.as_u16()),
        0,
    );
    evidence.profile_id = Some(&grant.profile_id);
    evidence.caller_key_id = Some(key_id.to_string());
    evidence.grant_revision = Some(&grant.route_revision);
    state.evidence.record(&evidence);
    let data: Vec<Value> = grant
        .models
        .iter()
        .filter(|model| state.config.resolve(&grant.profile_id, model).is_some())
        .map(|model| json!({"id": model, "object": "model", "owned_by": "clasho"}))
        .collect();
    let mut response = axum::Json(json!({"object": "list", "data": data})).into_response();
    response.headers_mut().insert(
        REQUEST_ID_HEADER,
        request_id.parse().expect("request id header"),
    );
    response
}

fn authenticate(keys: &CallerKeyStore, headers: &HeaderMap) -> Option<(Uuid, CallerGrant)> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, secret) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("Bearer") || secret.is_empty() {
        return None;
    }
    keys.authenticate(secret)
}

fn requested_model(body: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(body)
        .ok()?
        .get("model")?
        .as_str()
        .map(str::to_owned)
}

fn error_response(
    status: StatusCode,
    code: &'static str,
    message: &'static str,
    request_id: &str,
) -> Response {
    error_response_with_type(status, "invalid_request_error", code, message, request_id)
}

fn error_response_with_type(
    status: StatusCode,
    error_type: &'static str,
    code: &'static str,
    message: &'static str,
    request_id: &str,
) -> Response {
    let mut response = (
        status,
        axum::Json(json!({
            "error": {
                "type": error_type,
                "code": code,
                "message": message,
            },
            "requestId": request_id,
        })),
    )
        .into_response();
    if let Ok(value) = request_id.parse() {
        response.headers_mut().insert(REQUEST_ID_HEADER, value);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::State as AxumState, routing::post as axum_post, Json, Router};
    #[cfg(windows)]
    use std::path::Path;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tempfile::tempdir;
    #[cfg(windows)]
    use tokio::process::Command;

    struct Upstream {
        addr: SocketAddr,
        count: Arc<AtomicUsize>,
        last_body: Arc<Mutex<Option<Value>>>,
    }

    async fn spawn_upstream(status: u16) -> Upstream {
        spawn_upstream_with_backend_request_id(status, None).await
    }

    async fn spawn_upstream_with_backend_request_id(
        status: u16,
        backend_request_id: Option<&'static str>,
    ) -> Upstream {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let last_body = Arc::new(Mutex::new(None));
        let count_for_route = count.clone();
        let body_for_route = last_body.clone();
        let app = Router::new()
            .route(
                "/v1/chat/completions",
                axum_post(
                    move |AxumState(_): AxumState<()>, Json(body): Json<Value>| {
                        let count = count_for_route.clone();
                        let last_body = body_for_route.clone();
                        async move {
                            count.fetch_add(1, Ordering::SeqCst);
                            *last_body.lock().unwrap() = Some(body);
                            let mut response = (
                                StatusCode::from_u16(status).unwrap(),
                                Json(json!({"id": "upstream-response", "ok": true})),
                            )
                                .into_response();
                            if let Some(id) = backend_request_id {
                                response.headers_mut().insert(
                                    "x-oneapi-request-id",
                                    id.parse().expect("backend request id header"),
                                );
                            }
                            response
                        }
                    },
                ),
            )
            .with_state(());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Upstream {
            addr,
            count,
            last_body,
        }
    }

    struct SilentUpstream {
        addr: SocketAddr,
        count: Arc<AtomicUsize>,
    }

    struct ChunkedUpstream {
        addr: SocketAddr,
        count: Arc<AtomicUsize>,
    }

    struct PiSmokeUpstream {
        addr: SocketAddr,
        count: Arc<AtomicUsize>,
        request_id: Arc<Mutex<Option<String>>>,
        request_body: Arc<Mutex<Option<Value>>>,
    }

    struct NotifyOnDrop(Arc<tokio::sync::Notify>);

    impl Drop for NotifyOnDrop {
        fn drop(&mut self) {
            self.0.notify_one();
        }
    }

    /// Sends each frame as a separate body chunk, optionally leaving the
    /// response open forever after the last frame.
    async fn spawn_chunked_upstream(
        content_type: &'static str,
        frames: &'static [&'static str],
        stall: bool,
    ) -> ChunkedUpstream {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let count_for_route = count.clone();
        let app = Router::new()
            .route(
                "/v1/chat/completions",
                axum_post(move |Json(_body): Json<Value>| {
                    let count = count_for_route.clone();
                    async move {
                        count.fetch_add(1, Ordering::SeqCst);
                        let chunks = frames
                            .iter()
                            .map(|frame| {
                                Ok::<Bytes, io::Error>(Bytes::from_static(frame.as_bytes()))
                            })
                            .collect::<Vec<_>>();
                        let mut stream: std::pin::Pin<
                            Box<dyn futures::Stream<Item = Result<Bytes, io::Error>> + Send>,
                        > = Box::pin(futures::stream::iter(chunks));
                        if stall {
                            stream = Box::pin(stream.chain(futures::stream::pending()));
                        }
                        let mut response = Response::new(Body::from_stream(stream));
                        response
                            .headers_mut()
                            .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
                        response.headers_mut().insert(
                            "x-oneapi-request-id",
                            HeaderValue::from_static("backend-chunked"),
                        );
                        response
                    }
                }),
            )
            .with_state(());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        ChunkedUpstream { addr, count }
    }

    async fn spawn_cancellable_upstream() -> (ChunkedUpstream, Arc<tokio::sync::Notify>) {
        const FIRST_EVENT: &str = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"},\"finish_reason\":null}]}\n\n";
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let count_for_route = count.clone();
        let upstream_body_dropped = Arc::new(tokio::sync::Notify::new());
        let dropped_for_route = upstream_body_dropped.clone();
        let app = Router::new()
            .route(
                "/v1/chat/completions",
                axum_post(move |Json(_body): Json<Value>| {
                    let count = count_for_route.clone();
                    let dropped = dropped_for_route.clone();
                    async move {
                        count.fetch_add(1, Ordering::SeqCst);
                        let guard = NotifyOnDrop(dropped);
                        let mut sent = false;
                        let stream = futures::stream::poll_fn(move |_cx| {
                            let _keep_guard_until_stream_drop = &guard;
                            if sent {
                                std::task::Poll::Pending
                            } else {
                                sent = true;
                                std::task::Poll::Ready(Some(Ok::<Bytes, io::Error>(
                                    Bytes::from_static(FIRST_EVENT.as_bytes()),
                                )))
                            }
                        });
                        let mut response = Response::new(Body::from_stream(stream));
                        response.headers_mut().insert(
                            header::CONTENT_TYPE,
                            HeaderValue::from_static("text/event-stream"),
                        );
                        response.headers_mut().insert(
                            "x-oneapi-request-id",
                            HeaderValue::from_static("backend-cancellable"),
                        );
                        response
                    }
                }),
            )
            .with_state(());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (ChunkedUpstream { addr, count }, upstream_body_dropped)
    }

    async fn spawn_pi_smoke_upstream() -> PiSmokeUpstream {
        const STREAMING_RESPONSE: &str = concat!(
            "data: {\"id\":\"local-pi-smoke\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"clasho-chat\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\"},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"local-pi-smoke\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"clasho-chat\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"LOCAL_PI_SMOKE_OK\"},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"local-pi-smoke\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"clasho-chat\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let request_id = Arc::new(Mutex::new(None));
        let request_body = Arc::new(Mutex::new(None));
        let count_for_route = count.clone();
        let request_id_for_route = request_id.clone();
        let request_body_for_route = request_body.clone();
        let app = Router::new()
            .route(
                "/v1/chat/completions",
                axum_post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    let count = count_for_route.clone();
                    let request_id = request_id_for_route.clone();
                    let request_body = request_body_for_route.clone();
                    async move {
                        count.fetch_add(1, Ordering::SeqCst);
                        *request_id.lock().unwrap() = headers
                            .get(REQUEST_ID_HEADER)
                            .and_then(|value| value.to_str().ok())
                            .map(str::to_owned);
                        *request_body.lock().unwrap() = Some(body.clone());
                        if body["stream"] == true {
                            let mut response = Response::new(Body::from(STREAMING_RESPONSE));
                            response.headers_mut().insert(
                                header::CONTENT_TYPE,
                                HeaderValue::from_static("text/event-stream"),
                            );
                            response
                        } else {
                            (
                                StatusCode::OK,
                                axum::Json(json!({
                                    "id": "local-pi-smoke",
                                    "object": "chat.completion",
                                    "created": 1,
                                    "model": "clasho-chat",
                                    "choices": [{
                                        "index": 0,
                                        "message": {"role": "assistant", "content": "LOCAL_PI_SMOKE_OK"},
                                        "finish_reason": "stop"
                                    }],
                                    "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
                                })),
                            )
                                .into_response()
                        }
                    }
                }),
            )
            .with_state(());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        PiSmokeUpstream {
            addr,
            count,
            request_id,
            request_body,
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum PiFailure {
        BeforeDial,
        Cancel,
        RateLimit,
        BeforeEvent,
        AfterEvent,
    }

    async fn spawn_pi_failure_smoke_upstream(
        failure: PiFailure,
        dropped: Arc<tokio::sync::Notify>,
    ) -> PiSmokeUpstream {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let request_id = Arc::new(Mutex::new(None));
        let request_body = Arc::new(Mutex::new(None));
        let count_for_route = count.clone();
        let request_id_for_route = request_id.clone();
        let request_body_for_route = request_body.clone();
        let app = Router::new()
            .route(
                "/v1/chat/completions",
                axum_post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    let count = count_for_route.clone();
                    let dropped = dropped.clone();
                    let request_id = request_id_for_route.clone();
                    let request_body = request_body_for_route.clone();
                    async move {
                        count.fetch_add(1, Ordering::SeqCst);
                        *request_id.lock().unwrap() = headers
                            .get(REQUEST_ID_HEADER)
                            .and_then(|value| value.to_str().ok())
                            .map(str::to_owned);
                        *request_body.lock().unwrap() = Some(body);
                        if failure == PiFailure::Cancel {
                            let guard = NotifyOnDrop(dropped);
                            let stream = futures::stream::once(async { Ok::<_,io::Error>(Bytes::from_static(b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"PARTIAL\"},\"finish_reason\":null}]}\n\n")) })
                                .chain(futures::stream::once(async move {
                                    let _guard = guard;
                                    std::future::pending().await
                                }));
                            return Response::builder().header(header::CONTENT_TYPE, "text/event-stream").body(Body::from_stream(stream)).unwrap();
                        }
                        if failure != PiFailure::RateLimit {
                            let frames = (failure == PiFailure::AfterEvent).then_some(
                                "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"PARTIAL\"},\"finish_reason\":null}]}\n\n"
                            );
                            let body = futures::stream::iter(frames.map(Ok::<_, io::Error>))
                                .chain(futures::stream::once(async {
                                    tokio::time::sleep(Duration::from_millis(250)).await;
                                    Err(io::Error::from(io::ErrorKind::UnexpectedEof))
                                }));
                            return Response::builder().header(header::CONTENT_TYPE, "text/event-stream").body(Body::from_stream(body)).unwrap();
                        }
                        (
                            StatusCode::TOO_MANY_REQUESTS,
                            axum::Json(json!({
                                "error": {
                                    "message": "LOCAL_PI_SYNTHETIC_RATE_LIMIT",
                                    "type": "rate_limit_error",
                                    "code": "local_fixture_rate_limit"
                                }
                            })),
                        ).into_response()
                    }
                }),
            )
            .with_state(());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        PiSmokeUpstream {
            addr,
            count,
            request_id,
            request_body,
        }
    }

    type PiToolRequest = (Option<String>, Value);

    struct PiToolSmokeUpstream {
        addr: SocketAddr,
        count: Arc<AtomicUsize>,
        requests: Arc<Mutex<Vec<PiToolRequest>>>,
    }

    async fn spawn_pi_tool_smoke_upstream(fixture_path: String) -> PiToolSmokeUpstream {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let count_for_route = count.clone();
        let requests_for_route = requests.clone();
        let app = Router::new()
            .route(
                "/v1/chat/completions",
                axum_post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    let attempt = count_for_route.fetch_add(1, Ordering::SeqCst);
                    let requests = requests_for_route.clone();
                    let fixture_path = fixture_path.clone();
                    async move {
                        let request_id = headers
                            .get(REQUEST_ID_HEADER)
                            .and_then(|value| value.to_str().ok())
                            .map(str::to_owned);
                        requests.lock().unwrap().push((request_id, body));

                        let body = if attempt == 0 {
                            let arguments =
                                serde_json::to_string(&json!({"path": fixture_path})).unwrap();
                            let call = json!({
                                "id": "local-pi-tool-call",
                                "object": "chat.completion.chunk",
                                "created": 1,
                                "model": "clasho-chat",
                                "choices": [{
                                    "index": 0,
                                    "delta": {
                                        "role": "assistant",
                                        "tool_calls": [{
                                            "index": 0,
                                            "id": "call_local_fixture_read",
                                            "type": "function",
                                            "function": {
                                                "name": "read",
                                                "arguments": arguments
                                            }
                                        }]
                                    },
                                    "finish_reason": null
                                }]
                            });
                            let finished = json!({
                                "id": "local-pi-tool-call",
                                "object": "chat.completion.chunk",
                                "created": 1,
                                "model": "clasho-chat",
                                "choices": [{
                                    "index": 0,
                                    "delta": {},
                                    "finish_reason": "tool_calls"
                                }]
                            });
                            format!(
                                "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                                serde_json::to_string(&call).unwrap(),
                                serde_json::to_string(&finished).unwrap(),
                            )
                        } else {
                            let role = json!({
                                "id": "local-pi-tool-result",
                                "object": "chat.completion.chunk",
                                "created": 2,
                                "model": "clasho-chat",
                                "choices": [{
                                    "index": 0,
                                    "delta": {"role": "assistant"},
                                    "finish_reason": null
                                }]
                            });
                            let content = json!({
                                "id": "local-pi-tool-result",
                                "object": "chat.completion.chunk",
                                "created": 2,
                                "model": "clasho-chat",
                                "choices": [{
                                    "index": 0,
                                    "delta": {"content": "LOCAL_PI_TOOL_RESULT_OK"},
                                    "finish_reason": null
                                }]
                            });
                            let finished = json!({
                                "id": "local-pi-tool-result",
                                "object": "chat.completion.chunk",
                                "created": 2,
                                "model": "clasho-chat",
                                "choices": [{
                                    "index": 0,
                                    "delta": {},
                                    "finish_reason": "stop"
                                }]
                            });
                            format!(
                                "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                                serde_json::to_string(&role).unwrap(),
                                serde_json::to_string(&content).unwrap(),
                                serde_json::to_string(&finished).unwrap(),
                            )
                        };

                        let mut response = Response::new(Body::from(body));
                        response.headers_mut().insert(
                            header::CONTENT_TYPE,
                            HeaderValue::from_static("text/event-stream"),
                        );
                        response
                    }
                }),
            )
            .with_state(());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        PiToolSmokeUpstream {
            addr,
            count,
            requests,
        }
    }

    #[cfg(windows)]
    fn pi_command(cli_path: &Path, args: &[&str]) -> Command {
        let is_script = cli_path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
            });
        if !is_script {
            let mut command = Command::new(cli_path);
            command.args(args);
            return command;
        }

        // Invoke Pi's JavaScript launcher directly through Node instead of
        // shelling out through cmd.exe; this preserves argument boundaries.
        let launcher = cli_path
            .parent()
            .expect("Pi command shim has a parent directory")
            .join("pi-launcher.js");
        assert!(launcher.is_file(), "Pi command shim has pi-launcher.js");
        let mut command = Command::new("node");
        command.arg(launcher).args(args);
        command
    }

    #[cfg(windows)]
    fn isolate_pi_process(command: &mut Command, data_dir: &Path, profile_dir: &Path, key: &str) {
        command.env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        if let Some(system_root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", &system_root).env(
                "COMSPEC",
                PathBuf::from(&system_root).join("System32/cmd.exe"),
            );
        }
        if let Some(temp) = std::env::var_os("TEMP") {
            command.env("TEMP", temp);
        }
        if let Some(tmp) = std::env::var_os("TMP") {
            command.env("TMP", tmp);
        }
        command
            .env("PI_CODING_AGENT_DIR", data_dir)
            .env("CLASHO_CALLER_KEY", key)
            .env("HOME", profile_dir)
            .env("USERPROFILE", profile_dir)
            .env("APPDATA", profile_dir.join("AppData/Roaming"))
            .env("LOCALAPPDATA", profile_dir.join("AppData/Local"))
            .env("XDG_CONFIG_HOME", profile_dir.join(".config"))
            .env("XDG_DATA_HOME", profile_dir.join(".local/share"))
            .env("XDG_CACHE_HOME", profile_dir.join(".cache"))
            .env("NO_COLOR", "1")
            .current_dir(profile_dir);
        command.kill_on_drop(true);
    }

    /// Accepts and reads the full request, then never sends response headers.
    async fn spawn_silent_upstream() -> SilentUpstream {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let count_for_route = count.clone();
        let app = Router::new().route(
            "/v1/chat/completions",
            axum_post(move |Json(_body): Json<Value>| {
                let count = count_for_route.clone();
                async move {
                    count.fetch_add(1, Ordering::SeqCst);
                    std::future::pending::<Response>().await
                }
            }),
        );
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        SilentUpstream { addr, count }
    }

    fn config(upstream: SocketAddr, evidence: &Path) -> GatewayConfig {
        fixture_config(upstream, evidence, "default")
    }

    pub(super) fn fixture_config(
        upstream: SocketAddr,
        evidence: &Path,
        profile: &str,
    ) -> GatewayConfig {
        let mut config = GatewayConfig::new(
            Some(Url::parse(&format!("http://{upstream}/v1")).unwrap()),
            Some(evidence.to_path_buf()),
        )
        .unwrap();
        config.model_mappings.push(ModelMapping {
            profile_id: profile.into(),
            alias: "clasho-chat".into(),
            model: "clasho-chat".into(),
        });
        config
    }

    fn config_with_first_event_timeout(
        upstream: SocketAddr,
        evidence: &Path,
        timeout: Duration,
    ) -> GatewayConfig {
        let mut config = config(upstream, evidence);
        config.first_event_timeout = timeout;
        config
    }

    fn grant() -> CallerGrant {
        CallerGrant {
            profile_id: "default".to_string(),
            route_revision: "generation-1".to_string(),
            models: vec!["clasho-chat".to_string()],
        }
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    #[tokio::test]
    async fn missing_key_does_not_reach_upstream() {
        let upstream = spawn_upstream(200).await;
        let temp = tempdir().unwrap();
        let gateway = AgentGateway::start(config(upstream.addr, temp.path()), "127.0.0.1:0")
            .await
            .unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .json(&json!({"model": "clasho-chat", "messages": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(upstream.count.load(Ordering::SeqCst), 0);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "authentication_error");
        assert_eq!(body["error"]["code"], "invalid_caller_key");
    }

    #[test]
    fn dispatch_requires_a_live_matching_revision() {
        let store = CallerKeyStore::default();
        let key = store.issue(grant()).unwrap();
        assert!(store.is_dispatchable(key.key_id(), "generation-1"));
        assert!(!store.is_dispatchable(key.key_id(), "generation-2"));
        assert!(!store.is_dispatchable(Uuid::new_v4(), "generation-1"));
        assert!(store.revoke(key.key_id()));
        assert!(!store.is_dispatchable(key.key_id(), "generation-1"));
    }

    #[test]
    fn a_new_route_generation_retires_earlier_profile_keys() {
        let store = CallerKeyStore::default();
        let (first_secret, first_id) = store.issue(grant()).unwrap().into_secret();
        let (same_generation, same_id) = store.issue(grant()).unwrap().into_secret();
        assert!(store.is_dispatchable(first_id, "generation-1"));
        assert!(store.is_dispatchable(same_id, "generation-1"));
        assert!(store.authenticate(&first_secret).is_some());
        assert!(store.authenticate(&same_generation).is_some());

        let mut rotated = grant();
        rotated.route_revision = "generation-2".to_string();
        let (rotated_secret, rotated_id) = store.issue(rotated).unwrap().into_secret();
        assert!(store.authenticate(&first_secret).is_none());
        assert!(store.authenticate(&same_generation).is_none());
        assert_eq!(store.authenticate(&rotated_secret).unwrap().0, rotated_id);
        assert!(!store.is_dispatchable(first_id, "generation-1"));
        assert!(!store.is_dispatchable(same_id, "generation-1"));
        assert!(store.is_dispatchable(rotated_id, "generation-2"));
    }

    #[tokio::test]
    async fn unsupported_protocol_path_is_not_forwarded() {
        let upstream = spawn_upstream(200).await;
        let temp = tempdir().unwrap();
        let gateway = AgentGateway::start(config(upstream.addr, temp.path()), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/responses", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "input": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(upstream.count.load(Ordering::SeqCst), 0);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "invalid_request_error");
        assert_eq!(body["error"]["code"], "unsupported_protocol");

        let unrelated = client()
            .get(format!("{}/health", gateway.base_url()))
            .send()
            .await
            .unwrap();
        assert_eq!(unrelated.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn ungranted_model_does_not_reach_upstream() {
        let upstream = spawn_upstream(200).await;
        let temp = tempdir().unwrap();
        let gateway = AgentGateway::start(config(upstream.addr, temp.path()), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "foreign-model", "messages": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(upstream.count.load(Ordering::SeqCst), 0);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "invalid_request_error");
        assert_eq!(body["error"]["code"], "scope_denied");
    }

    #[tokio::test]
    async fn missing_model_is_an_invalid_request() {
        let upstream = spawn_upstream(200).await;
        let temp = tempdir().unwrap();
        let gateway = AgentGateway::start(config(upstream.addr, temp.path()), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"messages": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(upstream.count.load(Ordering::SeqCst), 0);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "invalid_request_error");
        assert_eq!(body["error"]["code"], "invalid_request");
    }

    #[tokio::test]
    async fn granted_request_is_forwarded_exactly_once() {
        let upstream = spawn_upstream(200).await;
        let temp = tempdir().unwrap();
        let gateway = AgentGateway::start(config(upstream.addr, temp.path()), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": [{"role": "user", "content": "hi"}]}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().contains_key(REQUEST_ID_HEADER));
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);
        assert_eq!(
            upstream.last_body.lock().unwrap().as_ref().unwrap()["model"],
            "clasho-chat"
        );
        assert_eq!(
            upstream.last_body.lock().unwrap().as_ref().unwrap()["messages"][0]["content"],
            "hi"
        );
    }

    #[tokio::test]
    async fn inbound_request_id_is_replaced() {
        let upstream = spawn_upstream(200).await;
        let temp = tempdir().unwrap();
        let gateway = AgentGateway::start(config(upstream.addr, temp.path()), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .header(REQUEST_ID_HEADER, "forged-request-id")
            .json(&json!({"model": "clasho-chat", "messages": []}))
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let issued = response
            .headers()
            .get(REQUEST_ID_HEADER)
            .and_then(|value| value.to_str().ok())
            .unwrap();
        assert_ne!(issued, "forged-request-id");
        assert_eq!(Uuid::parse_str(issued).unwrap().to_string(), issued);
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn upstream_error_is_not_retried() {
        let upstream = spawn_upstream(500).await;
        let temp = tempdir().unwrap();
        let gateway = AgentGateway::start(config(upstream.addr, temp.path()), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "api_error");
        assert_eq!(body["error"]["code"], "upstream_rejected");
    }

    #[tokio::test]
    async fn connect_failure_records_not_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let temp = tempdir().unwrap();
        let evidence_root = temp.path().join("evidence");
        let gateway = AgentGateway::start(config(addr, &evidence_root), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "api_error");
        assert_eq!(body["error"]["code"], "backend_unavailable");
        let path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let text = fs::read_to_string(path).unwrap();
        let last: Value = serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["outcome"], "upstream_unavailable");
        assert_eq!(last["httpStatus"], 503);
        assert_eq!(last["requestedModel"], "clasho-chat");
        assert_eq!(last["delivery"], "not_sent");
        assert_eq!(last["attemptCount"], 1);
        assert!(last["upstreamModelId"].is_null());
        assert!(last["backendRequestId"].is_null());
        assert!(last["upstreamRequestId"].is_null());
    }

    #[tokio::test]
    async fn first_event_timeout_returns_504_without_retry() {
        let upstream = spawn_silent_upstream().await;
        let temp = tempdir().unwrap();
        let evidence_root = temp.path().join("evidence");
        let timeout = Duration::from_millis(250);
        let gateway = AgentGateway::start(
            config_with_first_event_timeout(upstream.addr, &evidence_root, timeout),
            "127.0.0.1:0",
        )
        .await
        .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let started = std::time::Instant::now();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": [], "stream": true}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "first-event deadline was not enforced promptly: {:?}",
            started.elapsed()
        );
        assert!(response.headers().contains_key(REQUEST_ID_HEADER));
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "api_error");
        assert_eq!(body["error"]["code"], "upstream_outcome_unknown");
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);

        let path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let text = fs::read_to_string(path).unwrap();
        let last: Value = serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["phase"], "result");
        assert_eq!(last["outcome"], "unknown");
        assert_eq!(last["httpStatus"], 504);
        assert_eq!(last["timeoutPhase"], "first_event");
        assert_eq!(last["delivery"], "possibly_sent");
        assert_eq!(last["attemptCount"], 1);
        assert!(last["backendRequestId"].is_null());
        assert!(last["upstreamRequestId"].is_null());
    }

    #[tokio::test]
    async fn first_event_timeout_ignores_heartbeat_and_role_only_frames() {
        let frames = &[
            ": keep-alive\n\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\"},\"finish_reason\":null}]}\n\n",
        ];
        let upstream = spawn_chunked_upstream("text/event-stream", frames, true).await;
        let temp = tempdir().unwrap();
        let evidence_root = temp.path().join("evidence");
        let timeout = Duration::from_millis(250);
        let gateway = AgentGateway::start(
            config_with_first_event_timeout(upstream.addr, &evidence_root, timeout),
            "127.0.0.1:0",
        )
        .await
        .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let started = std::time::Instant::now();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": [], "stream": true}))
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "heartbeat/role frames must not satisfy the first-event deadline: {:?}",
            started.elapsed()
        );
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "upstream_outcome_unknown");
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);

        let path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let text = fs::read_to_string(path).unwrap();
        let last: Value = serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["outcome"], "unknown");
        assert_eq!(last["httpStatus"], 504);
        assert_eq!(last["timeoutPhase"], "first_event");
        assert_eq!(last["delivery"], "possibly_sent");
        assert!(last["backendRequestId"].is_null());
        assert_eq!(last["attemptCount"], 1);
    }

    #[tokio::test]
    async fn first_text_delta_commits_with_buffered_non_deliverable_frames() {
        let frames = &[
            ": keep-alive\n\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"},\"finish_reason\":null}]}\n\n",
            "data: [DONE]\n\n",
        ];
        let upstream = spawn_chunked_upstream("text/event-stream", frames, false).await;
        let temp = tempdir().unwrap();
        let gateway = AgentGateway::start(config(upstream.addr, temp.path()), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": [], "stream": true}))
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.text().await.unwrap(), frames.concat());
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn non_stream_truncated_json_returns_502_without_retry() {
        let frames = &["{\"id\":\"upstream-response\",\"choices\":["];
        let upstream = spawn_chunked_upstream("application/json", frames, false).await;
        let temp = tempdir().unwrap();
        let evidence_root = temp.path().join("evidence");
        let gateway = AgentGateway::start(config(upstream.addr, &evidence_root), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": []}))
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "upstream_outcome_unknown");
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);

        let path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let text = fs::read_to_string(path).unwrap();
        let last: Value = serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["outcome"], "unknown");
        assert_eq!(last["httpStatus"], 502);
        assert_eq!(last["delivery"], "possibly_sent");
        assert!(last["backendRequestId"].is_null());
        assert_eq!(last["attemptCount"], 1);
    }

    #[tokio::test]
    async fn models_omits_granted_aliases_without_an_upstream() {
        let temp = tempdir().unwrap();
        let config = GatewayConfig::new(None, Some(temp.path().to_path_buf())).unwrap();
        let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .get(format!("{}/v1/models", gateway.base_url()))
            .bearer_auth(key.secret())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["data"], json!([]));
    }

    fn write_provider(root: &Path, addr: SocketAddr, mappings: Option<Value>) {
        let dir = root.join(CONFIG_DIR);
        fs::create_dir_all(&dir).unwrap();
        let mut config = json!({"schemaVersion": 1,"upstreamBaseUrl": format!("http://{addr}/v1")});
        if let Some(mappings) = mappings {
            config["modelMappings"] = mappings;
        }
        fs::write(dir.join(CONFIG_FILE), config.to_string()).unwrap();
    }

    #[tokio::test]
    async fn configured_alias_requires_both_profile_mapping_and_grant() {
        let upstream = spawn_upstream(200).await;
        let temp = tempdir().unwrap();
        write_provider(
            temp.path(),
            upstream.addr,
            Some(json!([
                {"profileId":"default","alias":"clasho-chat","model":"fixture/chat-v2"},
                {"profileId":"default","alias":"other","model":"fixture/other"}
            ])),
        );
        let gateway = AgentGateway::start(load_config(temp.path()).unwrap(), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let other = gateway
            .issue(CallerGrant {
                profile_id: "second".into(),
                ..grant()
            })
            .unwrap();
        let client = client();
        let list = client
            .get(format!("{}/v1/models", gateway.base_url()))
            .bearer_auth(key.secret())
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(
            list["data"],
            json!([{"id":"clasho-chat","object":"model","owned_by":"clasho"}])
        );
        let send = |secret: &str, model: &str| {
            client
                .post(format!("{}/v1/chat/completions", gateway.base_url()))
                .bearer_auth(secret)
                .json(&json!({"model":model,"messages":[],"stream":false}))
                .send()
        };
        assert_eq!(
            send(key.secret(), "clasho-chat").await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);
        assert_eq!(
            upstream.last_body.lock().unwrap().as_ref().unwrap(),
            &json!({"model":"fixture/chat-v2","messages":[],"stream":false})
        );
        assert_eq!(
            send(other.secret(), "clasho-chat").await.unwrap().status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            send(key.secret(), "other").await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn legacy_endpoint_without_model_mapping_never_dispatches() {
        let upstream = spawn_upstream(200).await;
        let temp = tempdir().unwrap();
        write_provider(temp.path(), upstream.addr, None);
        let gateway = AgentGateway::start(load_config(temp.path()).unwrap(), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model":"clasho-chat","messages":[]}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(upstream.count.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn missing_upstream_fails_closed() {
        let temp = tempdir().unwrap();
        let gateway = AgentGateway::start(
            GatewayConfig::new(None, Some(temp.path().to_path_buf())).unwrap(),
            "127.0.0.1:0",
        )
        .await
        .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "api_error");
        assert_eq!(body["error"]["code"], "backend_unavailable");
    }

    #[tokio::test]
    async fn revoked_key_is_rejected() {
        let temp = tempdir().unwrap();
        let gateway = AgentGateway::start(
            GatewayConfig::new(None, Some(temp.path().to_path_buf())).unwrap(),
            "127.0.0.1:0",
        )
        .await
        .unwrap();
        let key = gateway.issue(grant()).unwrap();
        assert!(gateway.revoke(key.key_id()));
        let response = client()
            .get(format!("{}/v1/models", gateway.base_url()))
            .bearer_auth(key.secret())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn invalid_or_non_loopback_upstream_is_rejected() {
        for raw in [
            "https://example.com/v1",
            "http://192.168.1.2:8080/v1",
            "http://user:pass@127.0.0.1:8080/v1",
            "http://127.0.0.1:8080/v1?q=1",
            "file:///tmp/upstream",
        ] {
            let url = Url::parse(raw).unwrap();
            assert!(validate_upstream_url(&url).is_err(), "{raw}");
        }
        assert!(validate_upstream_url(&Url::parse("http://127.0.0.1:15721/v1").unwrap()).is_ok());
        assert!(validate_upstream_url(&Url::parse("https://localhost:443/v1").unwrap()).is_ok());
    }

    #[test]
    fn missing_config_means_no_upstream_but_keeps_evidence_root() {
        let temp = tempdir().unwrap();
        let config = load_config(temp.path()).unwrap();
        assert!(config.upstream_base_url.is_none());
        assert_eq!(
            config.evidence_root,
            Some(temp.path().join("agent-gateway/evidence"))
        );
    }

    #[test]
    fn malformed_or_non_loopback_config_fails_closed() {
        let temp = tempdir().unwrap();
        let dir = temp.path().join("agent-gateway");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("upstream.json");
        for body in [
            b"not json".as_slice(),
            br#"{"schemaVersion":1,"upstreamBaseUrl":"https://example.com/v1"}"#.as_slice(),
            br#"{"schemaVersion":2,"upstreamBaseUrl":"http://127.0.0.1:1/v1"}"#.as_slice(),
        ] {
            fs::write(&path, body).unwrap();
            assert_eq!(
                load_config(temp.path()).err(),
                Some(GatewayError::InvalidConfig)
            );
        }
        fs::write(
            &path,
            br#"{"schemaVersion":1,"upstreamBaseUrl":"http://127.0.0.1:15721/v1"}"#,
        )
        .unwrap();
        let config = load_config(temp.path()).unwrap();
        assert_eq!(
            config.upstream_base_url.unwrap().as_str(),
            "http://127.0.0.1:15721/v1"
        );
    }

    #[test]
    fn evidence_records_unknown_fields_as_null() {
        let temp = tempdir().unwrap();
        let writer = EvidenceWriter::new(Some(temp.path().to_path_buf()));
        let evidence = AttemptEvidence::result("request-1", "rejected_auth", Some(401), 0);
        writer.record(&evidence);
        let path = temp
            .path()
            .join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let line = fs::read_to_string(path).unwrap();
        let value: Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(value["requestId"], "request-1");
        assert_eq!(value["attemptCount"], 0);
        assert!(value["channel"].is_null());
        assert!(value["upstreamModelId"].is_null());
        assert!(value["backendRequestId"].is_null());
        assert!(value["upstreamRequestId"].is_null());
        assert!(value["profileId"].is_null());
        assert!(value["delivery"].is_null());
        assert!(value["stream"].is_null());
    }

    #[tokio::test]
    async fn forwarded_evidence_marks_one_attempt_and_null_channel() {
        let upstream = spawn_upstream(200).await;
        let temp = tempdir().unwrap();
        let evidence_root = temp.path().join("evidence");
        let gateway = AgentGateway::start(config(upstream.addr, &evidence_root), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": [], "stream": false}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response_request_id = response
            .headers()
            .get(REQUEST_ID_HEADER)
            .and_then(|value| value.to_str().ok())
            .expect("response request id");
        let path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let text = fs::read_to_string(path).unwrap();
        let last: Value = serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["requestId"], response_request_id);
        assert_eq!(last["phase"], "result");
        assert_eq!(last["outcome"], "forwarded");
        assert_eq!(last["attemptCount"], 1);
        assert_eq!(last["profileId"], "default");
        assert_eq!(last["requestedModel"], "clasho-chat");
        assert_eq!(last["delivery"], "started");
        assert!(last["channel"].is_null());
        assert!(last["upstreamModelId"].is_null());
        assert!(last["backendRequestId"].is_null());
        assert!(last["upstreamRequestId"].is_null());
    }

    #[tokio::test]
    async fn cancelling_a_delivered_sse_stream_records_terminal_evidence_once() {
        let (upstream, upstream_body_dropped) = spawn_cancellable_upstream().await;
        let temp = tempdir().unwrap();
        let evidence_root = temp.path().join("evidence");
        let gateway = AgentGateway::start(config(upstream.addr, &evidence_root), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let mut response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": [], "stream": true}))
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let request_id = response
            .headers()
            .get(REQUEST_ID_HEADER)
            .and_then(|value| value.to_str().ok())
            .expect("response request id")
            .to_owned();
        let first_event = response.chunk().await.unwrap().expect("first SSE event");
        assert!(String::from_utf8_lossy(&first_event).contains("Hi"));

        drop(response);
        tokio::time::timeout(Duration::from_secs(2), upstream_body_dropped.notified())
            .await
            .expect("cancelling the client response drops the upstream body");
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);

        let path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let text = fs::read_to_string(path).unwrap();
        let rows = text
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        let terminal_rows = rows
            .iter()
            .filter(|row| row["outcome"] == "client_cancelled")
            .collect::<Vec<_>>();
        assert_eq!(terminal_rows.len(), 1);
        let terminal = terminal_rows[0];
        assert_eq!(terminal["requestId"], request_id);
        assert_eq!(terminal["outcome"], "client_cancelled");
        assert_eq!(terminal["delivery"], "cancelled");
        assert_eq!(terminal["attemptCount"], 1);
    }

    #[tokio::test]
    async fn unlinked_response_header_cannot_establish_request_identity() {
        let upstream = spawn_upstream_with_backend_request_id(200, Some("backend-request-1")).await;
        let temp = tempdir().unwrap();
        let evidence_root = temp.path().join("evidence");
        let gateway = AgentGateway::start(config(upstream.addr, &evidence_root), "127.0.0.1:0")
            .await
            .unwrap();
        let key = gateway.issue(grant()).unwrap();
        let response = client()
            .post(format!("{}/v1/chat/completions", gateway.base_url()))
            .bearer_auth(key.secret())
            .json(&json!({"model": "clasho-chat", "messages": [], "stream": false}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let text = fs::read_to_string(path).unwrap();
        let last: Value = serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["requestedModel"], "clasho-chat");
        assert!(last["backendRequestId"].is_null());
        assert!(last["upstreamModelId"].is_null());
        assert!(last["upstreamRequestId"].is_null());
    }

    #[test]
    fn ambiguous_and_invalid_model_mappings_fail_closed() {
        let temp = tempdir().unwrap();
        let valid = json!({"profileId":"default","alias":"clasho-chat","model":"fixture/chat"});
        for entries in [
            json!([valid, valid]),
            json!([{"profileId":"default","alias":"clasho-chat","model":" "}]),
            json!([{"alias":"clasho-chat","model":"fixture/chat"}]),
        ] {
            write_provider(
                temp.path(),
                "127.0.0.1:1234".parse().unwrap(),
                Some(entries),
            );
            assert_eq!(
                load_config(temp.path()).err(),
                Some(GatewayError::InvalidConfig)
            );
        }
    }

    #[tokio::test]
    async fn reused_ids_do_not_join_profiles_or_invent_upstream_attribution() {
        let upstream = spawn_upstream_with_backend_request_id(200, Some("reused")).await;
        let temp = tempdir().unwrap();
        write_provider(
            temp.path(),
            upstream.addr,
            Some(json!([
                {"profileId":"default","alias":"clasho-chat","model":"fixture/one"},
                {"profileId":"second","alias":"clasho-chat","model":"fixture/two"}
            ])),
        );
        let gateway = AgentGateway::start(load_config(temp.path()).unwrap(), "127.0.0.1:0")
            .await
            .unwrap();
        let mut inbound = "reused".to_owned();
        for (profile, target) in [("default", "fixture/one"), ("second", "fixture/two")] {
            let key = gateway
                .issue(CallerGrant {
                    profile_id: profile.into(),
                    ..grant()
                })
                .unwrap();
            let response = client()
                .post(format!("{}/v1/chat/completions", gateway.base_url()))
                .bearer_auth(key.secret())
                .header(REQUEST_ID_HEADER, &inbound)
                .json(&json!({"model":"clasho-chat","messages":[]}))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(
                upstream.last_body.lock().unwrap().as_ref().unwrap()["model"],
                target
            );
            let issued = response.headers()[REQUEST_ID_HEADER].to_str().unwrap();
            assert_ne!(issued, inbound);
            let evidence = temp
                .path()
                .join(CONFIG_DIR)
                .join("evidence")
                .join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
            let rows: Vec<Value> = fs::read_to_string(evidence)
                .unwrap()
                .lines()
                .map(|s| serde_json::from_str::<Value>(s).unwrap())
                .filter(|row| row["requestId"] == issued)
                .collect();
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0]["phase"], "intent");
            assert_eq!(rows[1]["outcome"], "forwarded");
            for row in rows {
                assert_eq!(row["profileId"], profile);
                assert_eq!(row["callerKeyId"], key.key_id().to_string());
                for field in [
                    "channel",
                    "upstreamModelId",
                    "backendRequestId",
                    "upstreamRequestId",
                ] {
                    assert_eq!(row.get(field), Some(&Value::Null));
                }
            }
            inbound = issued.to_owned();
        }
        assert_eq!(upstream.count.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn port_conflict_is_reported_without_touching_the_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let temp = tempdir().unwrap();
        let error = AgentGateway::start(
            GatewayConfig::new(None, Some(temp.path().to_path_buf())).unwrap(),
            &addr,
        )
        .await
        .err()
        .expect("port conflict");
        assert_eq!(error, GatewayError::PortConflict);
    }

    /// Local Pi CLI smoke only; this does not qualify the locked PI 1.8.0
    /// candidate or satisfy PI-PREVIEW acceptance. On Windows, run with:
    /// `$env:CLASHO_PI_CLI='C:\path\to\pi.cmd'; cargo test --manifest-path src-tauri/Cargo.toml --lib agent_gateway::tests::installed_pi_cli_110_routes_through_local_gateway -- --ignored --exact --nocapture`
    /// It uses a fresh PI_CODING_AGENT_DIR and temporary profile, and never
    /// reads or writes the operator's `~/.pi/agent` data.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "local Pi CLI smoke; set CLASHO_PI_CLI and rerun with -- --ignored"]
    async fn installed_pi_cli_110_routes_through_local_gateway() {
        const EXPECTED_VERSION: &str = "1.10.0";
        const PROMPT: &str = "Reply exactly LOCAL_PI_SMOKE_OK.";
        let cli_path = std::env::var_os("CLASHO_PI_CLI")
            .map(PathBuf::from)
            .expect("set CLASHO_PI_CLI to the installed local Pi executable or pi.cmd");
        assert!(
            cli_path.is_file(),
            "CLASHO_PI_CLI must point to a local file"
        );
        let temp = tempdir().unwrap();
        let profile_dir = temp.path().join("isolated-profile");
        let agent_dir = temp.path().join("pi-agent");
        let evidence_root = temp.path().join("evidence");
        std::fs::create_dir_all(&profile_dir).unwrap();
        std::fs::create_dir_all(&agent_dir).unwrap();

        let upstream = spawn_pi_smoke_upstream().await;
        let gateway = AgentGateway::start(config(upstream.addr, &evidence_root), "127.0.0.1:0")
            .await
            .unwrap();
        assert!(gateway.base_url().starts_with("http://127.0.0.1:"));
        let key = gateway.issue(grant()).unwrap();
        let caller_key = key.secret().to_owned();
        let models = json!({
            "providers": {
                "clasho": {
                    "baseUrl": format!("{}/v1", gateway.base_url()),
                    "apiKey": "$CLASHO_CALLER_KEY",
                    "api": "openai-completions",
                    "models": [{
                        "id": "clasho-chat",
                        "name": "Clasho local Pi smoke",
                        "contextWindow": 8192,
                        "maxTokens": 64
                    }]
                }
            }
        });
        let models_path = agent_dir.join("models.json");
        std::fs::write(&models_path, serde_json::to_vec_pretty(&models).unwrap()).unwrap();
        let settings_path = agent_dir.join("settings.json");
        std::fs::write(
            &settings_path,
            serde_json::to_vec(&json!({
                "retry": {
                    "enabled": false,
                    "maxRetries": 0,
                    "provider": {"maxRetries": 0}
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let models_text = std::fs::read_to_string(&models_path).unwrap();
        assert!(models_text.contains("$CLASHO_CALLER_KEY"));
        assert!(!models_text.contains(&caller_key));

        let mut version_command = pi_command(&cli_path, &["--version"]);
        isolate_pi_process(&mut version_command, &agent_dir, &profile_dir, &caller_key);
        let version_output =
            tokio::time::timeout(Duration::from_secs(20), version_command.output())
                .await
                .expect("Pi version command timed out")
                .expect("Pi version command failed to start");
        assert!(
            version_output.status.success(),
            "Pi --version failed: {}",
            String::from_utf8_lossy(&version_output.stderr)
        );
        let version_text = format!(
            "{}{}",
            String::from_utf8_lossy(&version_output.stdout),
            String::from_utf8_lossy(&version_output.stderr)
        );
        assert!(
            version_text.contains(EXPECTED_VERSION),
            "local smoke expects Pi {EXPECTED_VERSION}"
        );

        let mut command = pi_command(
            &cli_path,
            &["--print", "--model", "clasho/clasho-chat", PROMPT],
        );
        isolate_pi_process(&mut command, &agent_dir, &profile_dir, &caller_key);
        let output = tokio::time::timeout(Duration::from_secs(90), command.output())
            .await
            .expect("Pi request timed out")
            .expect("Pi command failed to start");
        assert!(output.status.success(), "Pi --print command failed");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("LOCAL_PI_SMOKE_OK"),
            "Pi did not print the fake upstream answer"
        );
        assert_eq!(upstream.count.load(Ordering::SeqCst), 1);

        let request_id = upstream
            .request_id
            .lock()
            .unwrap()
            .clone()
            .expect("fake upstream captured the gateway request id");
        let request_body = upstream
            .request_body
            .lock()
            .unwrap()
            .clone()
            .expect("fake upstream captured the Pi request");
        assert_eq!(request_body["model"], "clasho-chat");
        assert!(request_body.to_string().contains(PROMPT));

        let evidence_path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let evidence = std::fs::read_to_string(evidence_path).unwrap();
        let rows = evidence
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|row| row["requestId"] == request_id)
            .collect::<Vec<_>>();
        let intents = rows
            .iter()
            .filter(|row| row["phase"] == "intent")
            .collect::<Vec<_>>();
        let forwarded = rows
            .iter()
            .filter(|row| row["outcome"] == "forwarded")
            .collect::<Vec<_>>();
        assert_eq!(intents.len(), 1);
        assert_eq!(forwarded.len(), 1);
        assert_eq!(intents[0]["attemptCount"], 1);
        assert_eq!(forwarded[0]["requestedModel"], "clasho-chat");
        assert_eq!(forwarded[0]["profileId"], "default");
    }

    /// Local Pi tool-call smoke only; it reads one synthetic fixture through
    /// Pi's built-in `read` tool and never enables shell, network, edit, or
    /// write tools. On Windows, run with:
    /// `$env:CLASHO_PI_CLI='C:\path\to\pi.cmd'; cargo test --manifest-path src-tauri/Cargo.toml --lib agent_gateway::tests::installed_pi_cli_110_executes_safe_read_tool_through_local_gateway -- --ignored --exact --nocapture`
    /// The isolated Pi directories and current directory are all temporary.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "local Pi CLI tool smoke; set CLASHO_PI_CLI and rerun with -- --ignored"]
    async fn installed_pi_cli_110_executes_safe_read_tool_through_local_gateway() {
        const EXPECTED_VERSION: &str = "1.10.0";
        const FIXTURE_CONTENT: &str = "SAFE_LOCAL_PI_TOOL_FIXTURE_7f84b";
        const FINAL_RESPONSE: &str = "LOCAL_PI_TOOL_RESULT_OK";
        const PROMPT: &str =
            "Use the read tool to read the provided local fixture, then report its contents.";

        let cli_path = std::env::var_os("CLASHO_PI_CLI")
            .map(PathBuf::from)
            .expect("set CLASHO_PI_CLI to the installed local Pi executable or pi.cmd");
        assert!(
            cli_path.is_file(),
            "CLASHO_PI_CLI must point to a local file"
        );

        let temp = tempdir().unwrap();
        let profile_dir = temp.path().join("isolated-profile");
        let agent_dir = temp.path().join("pi-agent");
        let evidence_root = temp.path().join("evidence");
        std::fs::create_dir_all(&profile_dir).unwrap();
        std::fs::create_dir_all(&agent_dir).unwrap();
        let fixture_path = temp.path().join("safe-read-fixture.txt");
        std::fs::write(&fixture_path, FIXTURE_CONTENT).unwrap();

        let upstream =
            spawn_pi_tool_smoke_upstream(fixture_path.to_string_lossy().into_owned()).await;
        let gateway = AgentGateway::start(config(upstream.addr, &evidence_root), "127.0.0.1:0")
            .await
            .unwrap();
        assert!(gateway.base_url().starts_with("http://127.0.0.1:"));
        let key = gateway.issue(grant()).unwrap();
        let caller_key = key.secret().to_owned();
        let models = json!({
            "providers": {
                "clasho": {
                    "baseUrl": format!("{}/v1", gateway.base_url()),
                    "apiKey": "$CLASHO_CALLER_KEY",
                    "api": "openai-completions",
                    "models": [{
                        "id": "clasho-chat",
                        "name": "Clasho local Pi tool smoke",
                        "contextWindow": 8192,
                        "maxTokens": 128
                    }]
                }
            }
        });
        let models_path = agent_dir.join("models.json");
        std::fs::write(&models_path, serde_json::to_vec_pretty(&models).unwrap()).unwrap();
        std::fs::write(
            agent_dir.join("settings.json"),
            serde_json::to_vec(&json!({
                "retry": {
                    "enabled": false,
                    "maxRetries": 0,
                    "provider": {"maxRetries": 0}
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let models_text = std::fs::read_to_string(&models_path).unwrap();
        assert!(models_text.contains("$CLASHO_CALLER_KEY"));
        assert!(!models_text.contains(&caller_key));

        let mut version_command = pi_command(&cli_path, &["--version"]);
        isolate_pi_process(&mut version_command, &agent_dir, &profile_dir, &caller_key);
        version_command.current_dir(temp.path());
        let version_output =
            tokio::time::timeout(Duration::from_secs(20), version_command.output())
                .await
                .expect("Pi version command timed out")
                .expect("Pi version command failed to start");
        assert!(
            version_output.status.success(),
            "Pi --version failed: {}",
            String::from_utf8_lossy(&version_output.stderr)
        );
        let version_text = format!(
            "{}{}",
            String::from_utf8_lossy(&version_output.stdout),
            String::from_utf8_lossy(&version_output.stderr)
        );
        assert!(
            version_text.contains(EXPECTED_VERSION),
            "local tool smoke expects Pi {EXPECTED_VERSION}"
        );

        let mut command = pi_command(
            &cli_path,
            &[
                "--print",
                "--tools",
                "read",
                "--model",
                "clasho/clasho-chat",
                PROMPT,
            ],
        );
        isolate_pi_process(&mut command, &agent_dir, &profile_dir, &caller_key);
        command.current_dir(temp.path());
        let output = tokio::time::timeout(Duration::from_secs(120), command.output())
            .await
            .expect("Pi tool-call request timed out")
            .expect("Pi tool-call command failed to start");
        assert!(
            output.status.success(),
            "Pi --print tool call failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains(FINAL_RESPONSE),
            "Pi did not print the fake upstream's final answer: {stdout}"
        );
        assert_eq!(upstream.count.load(Ordering::SeqCst), 2);

        let requests = upstream.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 2);
        let request_ids = requests
            .iter()
            .map(|(request_id, _)| request_id.clone().expect("gateway request id"))
            .collect::<Vec<_>>();
        assert_ne!(request_ids[0], request_ids[1]);
        assert_eq!(requests[0].1["model"], "clasho-chat");
        assert_eq!(requests[0].1["stream"], true);
        assert!(requests[0].1.to_string().contains(PROMPT));
        assert!(requests[0].1.to_string().contains("\"name\":\"read\""));

        let messages = requests[1].1["messages"]
            .as_array()
            .expect("second request contains chat messages");
        assert!(messages.iter().any(|message| {
            message["role"] == "assistant" && message["tool_calls"][0]["function"]["name"] == "read"
        }));
        assert!(messages.iter().any(|message| {
            message["role"] == "tool"
                && message["content"]
                    .as_str()
                    .is_some_and(|content| content.contains(FIXTURE_CONTENT))
        }));

        let evidence_path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let evidence = std::fs::read_to_string(evidence_path).unwrap();
        let rows = evidence
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        for request_id in request_ids {
            let linked = rows
                .iter()
                .filter(|row| row["requestId"] == request_id)
                .collect::<Vec<_>>();
            let intents = linked
                .iter()
                .filter(|row| row["phase"] == "intent")
                .collect::<Vec<_>>();
            let forwarded = linked
                .iter()
                .filter(|row| row["outcome"] == "forwarded")
                .collect::<Vec<_>>();
            assert_eq!(intents.len(), 1);
            assert_eq!(forwarded.len(), 1);
            assert_eq!(intents[0]["attemptCount"], 1);
            assert_eq!(forwarded[0]["requestedModel"], "clasho-chat");
            assert_eq!(forwarded[0]["profileId"], "default");
        }
    }

    /// Verifies that a real local Pi client surfaces an upstream rate limit
    /// without generating a retry. All Pi state and credentials are isolated.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "local Pi CLI failure smoke; set CLASHO_PI_CLI and rerun with -- --ignored"]
    async fn installed_pi_cli_110_does_not_retry_local_rate_limit() {
        run_pi_failure(PiFailure::RateLimit).await;
    }

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "local Pi CLI disconnect smoke; run serially with CLASHO_PI_CLI"]
    async fn installed_pi_cli_110_does_not_retry_disconnect_before_event() {
        run_pi_failure(PiFailure::BeforeEvent).await;
    }

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "local Pi CLI disconnect smoke; run serially with CLASHO_PI_CLI"]
    async fn installed_pi_cli_110_does_not_retry_disconnect_after_event() {
        run_pi_failure(PiFailure::AfterEvent).await;
    }

    #[tokio::test]
    #[ignore = "local Pi CLI smoke; run serially with CLASHO_PI_CLI"]
    async fn installed_pi_cli_110_rejects_before_dial() {
        run_pi_failure(PiFailure::BeforeDial).await;
    }

    #[tokio::test]
    #[ignore = "local Pi CLI smoke; run serially with CLASHO_PI_CLI"]
    async fn installed_pi_cli_110_aborts_live_stream() {
        run_pi_failure(PiFailure::Cancel).await;
    }

    async fn abort_pi_stream(mut command: Command, prompt: &str, dropped: &tokio::sync::Notify) {
        use std::process::Stdio;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let request = json!({"type":"prompt", "message":prompt});
        input
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
        let mut sent = false;
        loop {
            let line = lines
                .next_line()
                .await
                .unwrap()
                .expect("Pi RPC ended before abort");
            let event: Value = serde_json::from_str(&line).unwrap();
            if !sent && event["assistantMessageEvent"]["delta"] == "PARTIAL" {
                sent = true;
                input
                    .write_all(b"{\"type\":\"abort\",\"id\":\"cancel\"}\n")
                    .await
                    .unwrap();
            }
            if event["id"] == "cancel" {
                assert!(sent);
                assert_eq!(event["success"], true);
                break;
            }
        }
        tokio::time::timeout(Duration::from_secs(5), dropped.notified())
            .await
            .expect("upstream must close while Pi remains alive");
        assert!(child.try_wait().unwrap().is_none());
        drop(input);
        child.wait().await.unwrap();
    }

    #[cfg(windows)]
    async fn run_pi_failure(failure: PiFailure) {
        const EXPECTED_VERSION: &str = "1.10.0";
        const PROMPT: &str = "Reply exactly LOCAL_PI_SHOULD_NOT_COMPLETE.";
        let cli_path = std::env::var_os("CLASHO_PI_CLI")
            .map(PathBuf::from)
            .expect("set CLASHO_PI_CLI to a local Pi executable or pi.cmd");
        assert!(
            cli_path.is_file(),
            "CLASHO_PI_CLI must point to a local file"
        );

        let temp = tempdir().unwrap();
        let profile_dir = temp.path().join("isolated-profile");
        let source_dir = temp.path().join("synthetic-source-pi");
        let app_root = temp.path().join("synthetic-app-root");
        let evidence_root = temp.path().join("evidence");
        std::fs::create_dir_all(&profile_dir).unwrap();
        std::fs::create_dir_all(&source_dir).unwrap();

        let dropped = Arc::new(tokio::sync::Notify::new());
        let upstream = spawn_pi_failure_smoke_upstream(failure, dropped.clone()).await;
        let mut cfg = config(upstream.addr, &evidence_root);
        if failure == PiFailure::BeforeDial {
            cfg.upstream_base_url = None;
        }
        let gateway = AgentGateway::start(cfg, "127.0.0.1:43921")
            .await
            .expect("bind the product's managed gateway endpoint");
        let source_models = json!({"providers": {}});
        let source_settings = json!({
            "defaultProvider": "original",
            "defaultModel": "original-chat",
            "retry": {
                "enabled": true,
                "maxRetries": 3,
                "provider": {"maxRetries": 3}
            }
        });
        std::fs::write(
            source_dir.join("models.json"),
            serde_json::to_vec_pretty(&source_models).unwrap(),
        )
        .unwrap();
        std::fs::write(
            source_dir.join("settings.json"),
            serde_json::to_vec_pretty(&source_settings).unwrap(),
        )
        .unwrap();
        let source_models_bytes = std::fs::read(source_dir.join("models.json")).unwrap();
        let source_settings_bytes = std::fs::read(source_dir.join("settings.json")).unwrap();
        let preview = crate::pi_takeover::preview_at_for_test(
            &app_root,
            crate::pi_takeover::PiTakeoverPreviewRequest {
                profile_id: "default".to_string(),
                source_dir: Some(source_dir.to_string_lossy().into_owned()),
                base_url: None,
                model_id: None,
            },
        )
        .expect("preview synthetic source profile");
        let applied =
            crate::pi_takeover::apply_at_for_test(&app_root, "default", &preview.preview_id)
                .expect("apply synthetic source preview");
        assert!(applied.saved);
        let managed_launch =
            crate::pi_takeover::prepare_launch(&app_root, "default", "pi-failure-no-retry")
                .expect("materialize the product managed launch");
        let agent_dir = managed_launch.dir.clone();
        let route = managed_launch.route.as_ref().expect("active managed route");
        let key = gateway
            .issue(CallerGrant {
                profile_id: "default".to_string(),
                route_revision: route.generation.clone(),
                models: vec![route.model.clone()],
            })
            .unwrap();
        let caller_key = key.secret().to_owned();
        let runtime_settings: Value =
            serde_json::from_slice(&std::fs::read(agent_dir.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(runtime_settings["retry"]["enabled"], false);
        assert_eq!(runtime_settings["retry"]["maxRetries"], 0);
        assert_eq!(runtime_settings["retry"]["provider"]["maxRetries"], 0);
        assert_eq!(runtime_settings["defaultProvider"], "clasho");
        assert_eq!(runtime_settings["defaultModel"], "clasho-chat");
        let models_text = std::fs::read_to_string(agent_dir.join("models.json")).unwrap();
        assert!(models_text.contains("$CLASHO_CALLER_KEY"));
        assert!(!models_text.contains(&caller_key));

        let mut version_command = pi_command(&cli_path, &["--version"]);
        isolate_pi_process(&mut version_command, &agent_dir, &profile_dir, &caller_key);
        version_command.current_dir(temp.path());
        let version_output =
            tokio::time::timeout(Duration::from_secs(20), version_command.output())
                .await
                .expect("Pi version command timed out")
                .expect("Pi version command failed to start");
        assert!(version_output.status.success());
        let version_text = format!(
            "{}{}",
            String::from_utf8_lossy(&version_output.stdout),
            String::from_utf8_lossy(&version_output.stderr)
        );
        assert!(version_text.contains(EXPECTED_VERSION));

        if failure == PiFailure::Cancel {
            let mut command = pi_command(&cli_path, &["--mode", "rpc", "--no-session"]);
            isolate_pi_process(&mut command, &agent_dir, &profile_dir, &caller_key);
            tokio::time::timeout(
                Duration::from_secs(40),
                abort_pi_stream(command, PROMPT, &dropped),
            )
            .await
            .expect("Pi RPC timed out");
        } else {
            let mut command = pi_command(&cli_path, &["--print", PROMPT]);
            isolate_pi_process(&mut command, &agent_dir, &profile_dir, &caller_key);
            command.current_dir(temp.path());
            let output = tokio::time::timeout(Duration::from_secs(90), command.output())
                .await
                .expect("Pi failure smoke timed out")
                .expect("Pi command failed to start");
            assert!(
                !output.status.success(),
                "Pi must surface {failure:?} instead of returning an answer"
            );
            let pi_output = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            if failure == PiFailure::RateLimit {
                assert!(
                    pi_output.contains("LOCAL_PI_SYNTHETIC_RATE_LIMIT")
                        || pi_output.contains("429"),
                    "Pi output did not expose the rate-limit failure: {pi_output}"
                );
            }
        }
        if failure == PiFailure::BeforeDial {
            assert_eq!(upstream.count.load(Ordering::SeqCst), 0);
            let path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
            let evidence = std::fs::read_to_string(path).unwrap();
            assert_eq!(evidence.lines().count(), 1);
            let row: Value = serde_json::from_str(&evidence).unwrap();
            assert_eq!(row["delivery"], "not_sent");
            assert_eq!(row["attemptCount"], 0);
            assert_eq!(row["httpStatus"], 503);
            assert_eq!(row["outcome"], "upstream_unavailable");
        } else {
            assert_eq!(
                upstream.count.load(Ordering::SeqCst),
                1,
                "one Pi user intent must produce exactly one upstream request"
            );

            let request_id = upstream
                .request_id
                .lock()
                .unwrap()
                .clone()
                .expect("upstream captured gateway request ID");
            let request_body = upstream
                .request_body
                .lock()
                .unwrap()
                .clone()
                .expect("upstream captured Pi request body");
            assert_eq!(request_body["model"], "clasho-chat");
            assert!(request_body.to_string().contains(PROMPT));

            let evidence_path =
                evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
            let evidence = std::fs::read_to_string(evidence_path).unwrap();
            let rows = evidence
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .filter(|row| row["requestId"] == request_id)
                .collect::<Vec<_>>();
            assert!(rows.iter().any(|row| row["phase"] == "intent"));
            let (outcome, status) = match failure {
                PiFailure::BeforeDial => unreachable!(),
                PiFailure::Cancel => ("client_cancelled", 200),
                PiFailure::RateLimit => ("upstream_error", 429),
                PiFailure::BeforeEvent => ("unknown", 502),
                PiFailure::AfterEvent => ("stream_interrupted", 200),
            };
            let rejected = rows
                .iter()
                .find(|row| row["outcome"] == outcome)
                .expect("gateway records the upstream rejection");
            assert_eq!(rejected["httpStatus"], status);
            assert_eq!(rejected["attemptCount"], 1);
            assert_eq!(rejected["requestedModel"], "clasho-chat");
        }
        assert_eq!(
            std::fs::read(source_dir.join("models.json")).unwrap(),
            source_models_bytes
        );
        assert_eq!(
            std::fs::read(source_dir.join("settings.json")).unwrap(),
            source_settings_bytes
        );
        let restored = crate::pi_takeover::restore_at_for_test(&app_root, "default")
            .expect("restore synthetic profile after failure smoke");
        assert_eq!(restored.state, crate::pi_takeover::PiTakeoverState::None);
    }

    async fn check_original_session(
        child: &mut tokio::process::Child,
        lines: &mut tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
        id: &str,
    ) {
        use tokio::io::AsyncWriteExt;
        let request = json!({"type":"get_state","id":id});
        tokio::time::timeout(Duration::from_secs(20), async {
            child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(format!("{request}\n").as_bytes())
                .await
                .unwrap();
            loop {
                let line = lines
                    .next_line()
                    .await
                    .unwrap()
                    .expect("original Pi session exited");
                let event: Value = serde_json::from_str(&line).unwrap();
                if event["id"] == id {
                    assert_eq!(event["success"], true);
                    assert_eq!(event["data"]["model"]["provider"], "original");
                    assert_eq!(event["data"]["model"]["id"], "original-chat");
                    break;
                }
            }
        })
        .await
        .expect("original Pi session did not respond");
        assert!(child.try_wait().unwrap().is_none());
    }

    /// Product-path smoke for preview/apply, an isolated managed Pi launch,
    /// and restore. Both pre- and post-restore probes use the source profile
    /// with no CLI model override.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "local Pi takeover smoke; set CLASHO_PI_CLI and rerun with -- --ignored"]
    async fn installed_pi_cli_110_uses_managed_takeover_and_restores_source_route() {
        const EXPECTED_VERSION: &str = "1.10.0";
        const PROMPT: &str = "Reply exactly LOCAL_PI_SMOKE_OK.";
        const PROFILE_ID: &str = "default";
        let cli_path = std::env::var_os("CLASHO_PI_CLI")
            .map(PathBuf::from)
            .expect("set CLASHO_PI_CLI to a local Pi executable or pi.cmd");
        assert!(
            cli_path.is_file(),
            "CLASHO_PI_CLI must point to a local file"
        );

        let temp = tempdir().unwrap();
        let profile_dir = temp.path().join("isolated-profile");
        let source_dir = temp.path().join("synthetic-source-pi");
        let app_root = temp.path().join("synthetic-app-root");
        let managed_evidence = app_root.join(CONFIG_DIR).join("evidence");
        std::fs::create_dir_all(&profile_dir).unwrap();
        std::fs::create_dir_all(&source_dir).unwrap();

        let original_upstream = spawn_pi_smoke_upstream().await;
        let original_base_url = format!("http://{}/v1", original_upstream.addr);
        let source_models = json!({
            "providers": {
                "original": {
                    "baseUrl": original_base_url,
                    "apiKey": "LOCAL_ORIGINAL_ROUTE_FIXTURE_KEY",
                    "api": "openai-completions",
                    "models": [{
                        "id": "original-chat",
                        "name": "Synthetic original route",
                        "contextWindow": 8192,
                        "maxTokens": 64
                    }]
                }
            }
        });
        let source_settings = json!({
            "defaultProvider": "original",
            "defaultModel": "original-chat",
            "retry": {
                "enabled": true,
                "maxRetries": 3,
                "provider": {"maxRetries": 3}
            }
        });
        std::fs::write(
            source_dir.join("models.json"),
            serde_json::to_vec_pretty(&source_models).unwrap(),
        )
        .unwrap();
        std::fs::write(
            source_dir.join("settings.json"),
            serde_json::to_vec_pretty(&source_settings).unwrap(),
        )
        .unwrap();
        let original_models_bytes = std::fs::read(source_dir.join("models.json")).unwrap();
        let original_settings_bytes = std::fs::read(source_dir.join("settings.json")).unwrap();

        let key_for_probe = "LOCAL_SYNTHETIC_UNUSED_CALLER_KEY";
        let mut version_command = pi_command(&cli_path, &["--version"]);
        isolate_pi_process(
            &mut version_command,
            &source_dir,
            &profile_dir,
            key_for_probe,
        );
        version_command.current_dir(temp.path());
        let version_output =
            tokio::time::timeout(Duration::from_secs(20), version_command.output())
                .await
                .expect("Pi version command timed out")
                .expect("Pi version command failed to start");
        assert!(version_output.status.success());
        let version_text = format!(
            "{}{}",
            String::from_utf8_lossy(&version_output.stdout),
            String::from_utf8_lossy(&version_output.stderr)
        );
        assert!(version_text.contains(EXPECTED_VERSION));

        let probe_original_route = |current_dir: PathBuf| {
            let mut command = pi_command(&cli_path, &["--print", PROMPT]);
            isolate_pi_process(&mut command, &source_dir, &profile_dir, key_for_probe);
            command.current_dir(current_dir);
            command
        };
        let before = tokio::time::timeout(
            Duration::from_secs(90),
            probe_original_route(temp.path().to_path_buf()).output(),
        )
        .await
        .expect("pre-takeover Pi route probe timed out")
        .expect("pre-takeover Pi command failed to start");
        assert!(
            before.status.success(),
            "pre-takeover route probe failed: {}",
            String::from_utf8_lossy(&before.stderr)
        );
        assert!(String::from_utf8_lossy(&before.stdout).contains("LOCAL_PI_SMOKE_OK"));
        assert_eq!(original_upstream.count.load(Ordering::SeqCst), 1);
        let before_body = original_upstream
            .request_body
            .lock()
            .unwrap()
            .clone()
            .expect("original upstream captured the pre-takeover request");
        assert_eq!(before_body["model"], "original-chat");

        use std::process::Stdio;
        use tokio::io::{AsyncBufReadExt, BufReader};
        let mut original = pi_command(&cli_path, &["--mode", "rpc", "--no-session"]);
        isolate_pi_process(&mut original, &source_dir, &profile_dir, key_for_probe);
        let mut old_session = original
            .env_remove("CLASHO_CALLER_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(old_session.stdout.take().unwrap()).lines();
        check_original_session(&mut old_session, &mut lines, "before").await;

        let managed_upstream = spawn_pi_smoke_upstream().await;
        write_provider(
            &app_root,
            managed_upstream.addr,
            Some(json!([
                {"profileId":PROFILE_ID,"alias":"clasho-chat","model":"fixture/chat-v2"}
            ])),
        );
        let gateway = AgentGateway::start_default(&app_root)
            .await
            .expect("bind the product's managed gateway endpoint");
        let takeover_preview = crate::pi_takeover::preview_at_for_test(
            &app_root,
            crate::pi_takeover::PiTakeoverPreviewRequest {
                profile_id: PROFILE_ID.to_string(),
                source_dir: Some(source_dir.to_string_lossy().into_owned()),
                base_url: None,
                model_id: None,
            },
        )
        .expect("preview isolated synthetic Pi source");
        assert!(!takeover_preview.verified);
        let applied = crate::pi_takeover::apply_at_for_test(
            &app_root,
            PROFILE_ID,
            &takeover_preview.preview_id,
        )
        .expect("apply managed generation");
        assert!(applied.saved);
        assert!(!applied.verified);
        check_original_session(&mut old_session, &mut lines, "managed").await;

        let managed_launch =
            crate::pi_takeover::prepare_launch(&app_root, PROFILE_ID, "real-pi-local-smoke")
                .expect("materialize managed Pi launch");
        assert_eq!(managed_launch.route.as_ref().unwrap().model, "clasho-chat");
        let managed_settings: Value = serde_json::from_slice(
            &std::fs::read(managed_launch.dir.join("settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(managed_settings["defaultProvider"], "clasho");
        assert_eq!(managed_settings["defaultModel"], "clasho-chat");
        assert_eq!(managed_settings["retry"]["enabled"], false);
        assert_eq!(managed_settings["retry"]["maxRetries"], 0);
        assert_eq!(managed_settings["retry"]["provider"]["maxRetries"], 0);
        assert_eq!(
            std::fs::read(source_dir.join("settings.json")).unwrap(),
            original_settings_bytes,
            "materializing a Pi launch must not alter the source settings"
        );

        let route = managed_launch.route.as_ref().expect("active managed route");
        let caller_key = gateway
            .issue(CallerGrant {
                profile_id: PROFILE_ID.to_string(),
                route_revision: route.generation.clone(),
                models: vec![route.model.clone()],
            })
            .unwrap()
            .secret()
            .to_owned();
        let mut managed_command = pi_command(&cli_path, &["--print", PROMPT]);
        isolate_pi_process(
            &mut managed_command,
            &managed_launch.dir,
            &profile_dir,
            &caller_key,
        );
        managed_command.current_dir(temp.path());
        let managed_output =
            tokio::time::timeout(Duration::from_secs(90), managed_command.output())
                .await
                .expect("managed Pi request timed out")
                .expect("managed Pi command failed to start");
        assert!(
            managed_output.status.success(),
            "managed Pi request failed: {}",
            String::from_utf8_lossy(&managed_output.stderr)
        );
        assert!(String::from_utf8_lossy(&managed_output.stdout).contains("LOCAL_PI_SMOKE_OK"));
        assert_eq!(managed_upstream.count.load(Ordering::SeqCst), 1);
        let managed_body = managed_upstream
            .request_body
            .lock()
            .unwrap()
            .clone()
            .expect("managed upstream captured the request");
        assert_eq!(managed_body["model"], "fixture/chat-v2");
        assert!(managed_body.to_string().contains(PROMPT));
        let managed_request_id = managed_upstream
            .request_id
            .lock()
            .unwrap()
            .clone()
            .expect("managed upstream captured the gateway request ID");
        let evidence_path =
            managed_evidence.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let evidence = std::fs::read_to_string(evidence_path).unwrap();
        let rows = evidence
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|row| row["requestId"] == managed_request_id)
            .collect::<Vec<_>>();
        assert!(rows.iter().any(|row| row["phase"] == "intent"));
        assert!(rows.iter().any(|row| row["outcome"] == "forwarded"));
        assert!(rows.iter().all(|row| row["requestedModel"] == "clasho-chat"
            && row["grantRevision"] == route.generation
            && row["upstreamModelId"].is_null()));
        for (name, original) in [
            ("models.json", &original_models_bytes),
            ("settings.json", &original_settings_bytes),
        ] {
            let runtime = fs::read(managed_launch.dir.join(name)).unwrap();
            assert!(!String::from_utf8_lossy(&runtime).contains(&caller_key));
            println!(
                "{name} source={:x} session={:x}",
                Sha256::digest(original),
                Sha256::digest(runtime)
            );
        }
        println!("generation={}", route.generation);

        let restored = crate::pi_takeover::restore_at_for_test(&app_root, PROFILE_ID)
            .expect("restore managed Pi profile");
        assert_eq!(restored.state, crate::pi_takeover::PiTakeoverState::None);
        assert_eq!(
            std::fs::read(source_dir.join("models.json")).unwrap(),
            original_models_bytes
        );
        assert_eq!(
            std::fs::read(source_dir.join("settings.json")).unwrap(),
            original_settings_bytes
        );

        let after = tokio::time::timeout(
            Duration::from_secs(90),
            probe_original_route(temp.path().to_path_buf()).output(),
        )
        .await
        .expect("post-restore Pi route probe timed out")
        .expect("post-restore Pi command failed to start");
        assert!(
            after.status.success(),
            "post-restore route probe failed: {}",
            String::from_utf8_lossy(&after.stderr)
        );
        assert!(String::from_utf8_lossy(&after.stdout).contains("LOCAL_PI_SMOKE_OK"));
        assert_eq!(original_upstream.count.load(Ordering::SeqCst), 2);
        assert_eq!(
            managed_upstream.count.load(Ordering::SeqCst),
            1,
            "restored source routing must not reach the managed upstream"
        );
        let after_body = original_upstream
            .request_body
            .lock()
            .unwrap()
            .clone()
            .expect("original upstream captured the post-restore request");
        assert_eq!(after_body["model"], "original-chat");
        check_original_session(&mut old_session, &mut lines, "restored").await;
        drop(old_session.stdin.take());
        tokio::time::timeout(Duration::from_secs(15), old_session.wait())
            .await
            .expect("original Pi shutdown timed out")
            .unwrap();
    }
}

#[cfg(test)]
#[path = "agent_gateway/lifetime_tests.rs"]
mod lifetime_tests;
