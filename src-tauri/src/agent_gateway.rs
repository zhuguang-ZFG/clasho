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
            evidence_root,
            first_event_timeout: FIRST_EVENT_TIMEOUT,
            stream_idle_timeout: STREAM_IDLE_TIMEOUT,
            total_timeout: TOTAL_TIMEOUT,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GatewayConfigFile {
    schema_version: u32,
    upstream_base_url: String,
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
    GatewayConfig::new(upstream, evidence_root)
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
    /// Trusted backend request identifier from `X-Oneapi-Request-Id`.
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

    let payload: Value = match serde_json::from_slice(&body) {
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
    let Some(model) = payload.get("model").and_then(Value::as_str) else {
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
    if !grant.models.iter().any(|granted| granted == model) {
        let mut evidence = AttemptEvidence::result(
            &request_id,
            "rejected_model",
            Some(StatusCode::FORBIDDEN.as_u16()),
            0,
        );
        evidence.profile_id = Some(&grant.profile_id);
        evidence.caller_key_id = Some(key_id.to_string());
        evidence.grant_revision = Some(&grant.route_revision);
        evidence.requested_model = Some(model);
        state.evidence.record(&evidence);
        return error_response(
            StatusCode::FORBIDDEN,
            "scope_denied",
            "The caller key is not granted this model.",
            &request_id,
        );
    }

    let stream = payload.get("stream").and_then(Value::as_bool);
    let Some(base) = state.config.upstream_base_url.as_ref() else {
        let mut evidence = AttemptEvidence::result(
            &request_id,
            "upstream_unavailable",
            Some(StatusCode::SERVICE_UNAVAILABLE.as_u16()),
            0,
        );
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
            "No managed upstream is configured.",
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
        .body(body);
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
                    backend_request_id: None,
                    timeout_phase: deadline_phase(first_event_deadline, deadline),
                },
            )
        }
    };

    let status = response.status();
    let backend_request_id = response
        .headers()
        .get("x-oneapi-request-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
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
        evidence.backend_request_id = backend_request_id;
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
                        backend_request_id,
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
                evidence.backend_request_id = backend_request_id;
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
                evidence.backend_request_id = backend_request_id;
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
    evidence.backend_request_id = backend_request_id.clone();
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
                    backend_request_id: backend_request_id.clone(),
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
    backend_request_id: Option<String>,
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
        evidence.backend_request_id = self.backend_request_id.clone();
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
    backend_request_id: Option<String>,
    timeout_phase: &'a str,
}

fn first_event_timeout_response(state: &GatewayState, timed_out: TimedOutRequest<'_>) -> Response {
    let TimedOutRequest {
        request_id,
        grant,
        key_id,
        model,
        stream,
        backend_request_id,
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
    evidence.backend_request_id = backend_request_id;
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
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tempfile::tempdir;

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
        GatewayConfig::new(
            Some(Url::parse(&format!("http://{upstream}/v1")).unwrap()),
            Some(evidence.to_path_buf()),
        )
        .unwrap()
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
        assert_eq!(last["backendRequestId"], "backend-chunked");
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
        assert_eq!(last["backendRequestId"], "backend-chunked");
        assert_eq!(last["attemptCount"], 1);
    }

    #[tokio::test]
    async fn models_lists_only_the_grant() {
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
        assert_eq!(body["data"].as_array().unwrap().len(), 1);
        assert_eq!(body["data"][0]["id"], "clasho-chat");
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
        let path = evidence_root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")));
        let text = fs::read_to_string(path).unwrap();
        let last: Value = serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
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
    async fn backend_request_id_is_not_recorded_as_upstream_request_id() {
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
        assert_eq!(last["backendRequestId"], "backend-request-1");
        assert!(last["upstreamModelId"].is_null());
        assert!(last["upstreamRequestId"].is_null());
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
}

#[cfg(test)]
#[path = "agent_gateway/lifetime_tests.rs"]
mod lifetime_tests;
