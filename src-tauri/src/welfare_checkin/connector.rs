//! Connector registry and pinned HTTP transport.
//!
//! v1 registers no real site adapters. The registry and transport are still
//! fully validated so future adapters cannot accidentally talk to an origin or
//! path they did not declare, follow a redirect, or resolve to a private host.

use super::model::{CheckinResult, PinnedResponse, SiteEntry, TransportError};
use super::vault::SecretBytes;
use async_trait::async_trait;
use reqwest::redirect::Policy;
use reqwest::{Client, Method};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use url::{Host, Url};

const MAX_BODY_BYTES: usize = 64 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RegistryError {
    EmptyId,
    EmptyVersion,
    InvalidOrigin,
    InvalidPath,
    DuplicateId,
    DuplicateOrigin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HttpMethod {
    Get,
    Post,
}

pub(crate) struct HttpRequest<'a> {
    pub url: &'a Url,
    pub addresses: &'a [SocketAddr],
    pub method: HttpMethod,
    pub body: Option<&'a [u8]>,
    pub idempotency_key: Option<&'a str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RawResponse {
    pub status: u16,
    pub retry_after_seconds: Option<u64>,
    pub body: Vec<u8>,
}

#[async_trait]
pub(crate) trait SiteResolver: Send + Sync {
    async fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, TransportError>;
}

#[async_trait]
pub(crate) trait SiteHttpClient: Send + Sync {
    async fn send(&self, request: HttpRequest<'_>) -> Result<RawResponse, TransportError>;
}

#[async_trait]
pub(crate) trait SiteConnector: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> &'static str;
    fn origin(&self) -> &'static str;
    fn allowed_paths(&self) -> &'static [&'static str];
    fn operation_is_idempotent(&self) -> bool;
    async fn check_in(
        &self,
        credential: &SecretBytes,
        transport: &PinnedSiteTransport,
    ) -> CheckinResult;
}

pub(crate) struct ConnectorRegistry {
    by_id: HashMap<&'static str, Arc<dyn SiteConnector>>,
    by_origin: HashMap<String, Arc<dyn SiteConnector>>,
}

impl ConnectorRegistry {
    pub(crate) fn new() -> Self {
        Self {
            by_id: HashMap::new(),
            by_origin: HashMap::new(),
        }
    }

    pub(crate) fn register(
        &mut self,
        connector: Arc<dyn SiteConnector>,
    ) -> Result<(), RegistryError> {
        if connector.id().is_empty() {
            return Err(RegistryError::EmptyId);
        }
        if connector.version().is_empty() {
            return Err(RegistryError::EmptyVersion);
        }
        let origin = validate_connector_origin(connector.origin())?;
        validate_paths(connector.allowed_paths())?;
        if self.by_id.contains_key(connector.id()) {
            return Err(RegistryError::DuplicateId);
        }
        if self.by_origin.contains_key(&origin) {
            return Err(RegistryError::DuplicateOrigin);
        }
        self.by_id.insert(connector.id(), connector.clone());
        self.by_origin.insert(origin, connector);
        Ok(())
    }

    pub(crate) fn connector_for_site(&self, site: &SiteEntry) -> Option<Arc<dyn SiteConnector>> {
        if let Some(id) = site.connector_id.as_deref() {
            return self.by_id.get(id).cloned();
        }
        self.by_origin
            .get(&site.origin.origin().ascii_serialization())
            .cloned()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.by_id.len()
    }
}

fn validate_connector_origin(origin: &str) -> Result<String, RegistryError> {
    let parsed = Url::parse(origin).map_err(|_| RegistryError::InvalidOrigin)?;
    if parsed.scheme() != "https"
        || parsed.host().is_none()
        || parsed.username() != ""
        || parsed.password().is_some()
        || parsed.path() != "/"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || origin.contains('*')
    {
        return Err(RegistryError::InvalidOrigin);
    }
    Ok(parsed.origin().ascii_serialization())
}

fn validate_paths(paths: &[&str]) -> Result<(), RegistryError> {
    if paths.is_empty() {
        return Err(RegistryError::InvalidPath);
    }
    for path in paths {
        if !path.starts_with('/')
            || path.contains('?')
            || path.contains('#')
            || path.split('/').any(|segment| segment == "..")
        {
            return Err(RegistryError::InvalidPath);
        }
    }
    Ok(())
}

pub(crate) struct PinnedSiteTransport {
    origin: Url,
    allowed_paths: Arc<[String]>,
    resolver: Arc<dyn SiteResolver>,
    client: Arc<dyn SiteHttpClient>,
}

impl PinnedSiteTransport {
    pub(crate) fn for_connector(connector: &dyn SiteConnector) -> Self {
        let origin = Url::parse(connector.origin())
            .unwrap_or_else(|_| Url::parse("https://invalid.invalid").expect("static URL"));
        Self {
            origin,
            allowed_paths: connector
                .allowed_paths()
                .iter()
                .map(|path| (*path).to_string())
                .collect(),
            resolver: Arc::new(SystemResolver),
            client: Arc::new(ReqwestSiteHttpClient),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_parts(
        origin: &str,
        paths: &[&str],
        resolver: Arc<dyn SiteResolver>,
        client: Arc<dyn SiteHttpClient>,
    ) -> Self {
        Self {
            origin: Url::parse(origin).expect("test origin"),
            allowed_paths: paths.iter().map(|path| (*path).to_string()).collect(),
            resolver,
            client,
        }
    }

    pub(crate) async fn get(&self, path: &str) -> Result<PinnedResponse, TransportError> {
        self.request(HttpMethod::Get, path, None, None).await
    }

    pub(crate) async fn post(
        &self,
        path: &str,
        body: &[u8],
        idempotency_key: Option<&str>,
    ) -> Result<PinnedResponse, TransportError> {
        self.request(HttpMethod::Post, path, Some(body), idempotency_key)
            .await
    }

    async fn request(
        &self,
        method: HttpMethod,
        path: &str,
        body: Option<&[u8]>,
        idempotency_key: Option<&str>,
    ) -> Result<PinnedResponse, TransportError> {
        if !self.allowed_paths.iter().any(|allowed| allowed == path) {
            return Err(TransportError::PathNotAllowed);
        }
        if self.origin.scheme() != "https" {
            return Err(TransportError::RedirectRejected);
        }
        let url = self
            .origin
            .join(path)
            .map_err(|_| TransportError::DnsRejected)?;
        if url.origin() != self.origin.origin() || url.query().is_some() || url.fragment().is_some()
        {
            return Err(TransportError::DnsRejected);
        }
        let host = url.host_str().ok_or(TransportError::DnsRejected)?;
        let port = url
            .port_or_known_default()
            .ok_or(TransportError::DnsRejected)?;
        let addresses = match url.host() {
            Some(Host::Ipv4(ip)) => {
                if !is_public_ip(IpAddr::V4(ip)) {
                    return Err(TransportError::DnsRejected);
                }
                vec![SocketAddr::new(IpAddr::V4(ip), port)]
            }
            Some(Host::Ipv6(ip)) => {
                if !is_public_ip(IpAddr::V6(ip)) {
                    return Err(TransportError::DnsRejected);
                }
                vec![SocketAddr::new(IpAddr::V6(ip), port)]
            }
            Some(Host::Domain(_)) => {
                let ips = self.resolver.resolve(host, port).await?;
                if ips.is_empty() || ips.iter().any(|ip| !is_public_ip(*ip)) {
                    return Err(TransportError::DnsRejected);
                }
                ips.into_iter()
                    .map(|ip| SocketAddr::new(ip, port))
                    .collect()
            }
            None => return Err(TransportError::DnsRejected),
        };

        let response = self
            .client
            .send(HttpRequest {
                url: &url,
                addresses: &addresses,
                method,
                body,
                idempotency_key,
            })
            .await?;
        if (300..400).contains(&response.status) {
            return Err(TransportError::RedirectRejected);
        }
        if response.body.len() > MAX_BODY_BYTES {
            return Err(TransportError::BodyTooLarge);
        }
        Ok(PinnedResponse {
            status: response.status,
            retry_after_seconds: response.retry_after_seconds,
            body: response.body,
        })
    }
}

pub(crate) struct SystemResolver;

#[async_trait]
impl SiteResolver for SystemResolver {
    async fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, TransportError> {
        let mut addresses = tokio::net::lookup_host((host, port))
            .await
            .map_err(|_| TransportError::DnsRejected)?;
        let mut result = Vec::new();
        for address in addresses.by_ref() {
            result.push(address.ip());
        }
        if result.is_empty() {
            return Err(TransportError::DnsRejected);
        }
        Ok(result)
    }
}

pub(crate) struct ReqwestSiteHttpClient;

#[async_trait]
impl SiteHttpClient for ReqwestSiteHttpClient {
    async fn send(&self, request: HttpRequest<'_>) -> Result<RawResponse, TransportError> {
        let host = request.url.host_str().ok_or(TransportError::DnsRejected)?;
        let mut builder = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(REQUEST_TIMEOUT);
        if matches!(request.url.host(), Some(Host::Domain(_))) {
            builder = builder.resolve_to_addrs(host, request.addresses);
        }
        let client = builder
            .build()
            .map_err(|_| TransportError::NetworkUnknown)?;
        let method = match request.method {
            HttpMethod::Get => Method::GET,
            HttpMethod::Post => Method::POST,
        };
        let mut outbound = client.request(method, request.url.clone());
        if let Some(body) = request.body {
            outbound = outbound.body(body.to_vec());
        }
        if let Some(key) = request.idempotency_key {
            outbound = outbound.header("Idempotency-Key", key);
        }
        let response = outbound.send().await.map_err(map_reqwest_error)?;
        if let Some(length) = response.content_length() {
            if length > MAX_BODY_BYTES as u64 {
                return Err(TransportError::BodyTooLarge);
            }
        }
        let status = response.status().as_u16();
        let retry_after_seconds = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok());
        let mut body = Vec::new();
        let mut response = response;
        while let Some(chunk) = response.chunk().await.map_err(map_reqwest_error)? {
            if body.len() + chunk.len() > MAX_BODY_BYTES {
                return Err(TransportError::BodyTooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(RawResponse {
            status,
            retry_after_seconds,
            body,
        })
    }
}

fn map_reqwest_error(error: reqwest::Error) -> TransportError {
    if error.is_timeout() {
        TransportError::Timeout
    } else if error.is_redirect() {
        TransportError::RedirectRejected
    } else {
        TransportError::NetworkUnknown
    }
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_ipv4(ip),
        IpAddr::V6(ip) => is_public_ipv6(ip),
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && ip.octets()[2] == 100)
        || (a == 203 && b == 0 && ip.octets()[2] == 113))
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    let v4_mapped = ip.to_ipv4_mapped().is_some_and(|v4| !is_public_ipv4(v4));
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (segments[0] & 0xfe00) == 0xfc00
        || (segments[0] & 0xffc0) == 0xfe80
        || (segments[0] & 0xff00) == 0xff00
        || v4_mapped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use uuid::Uuid;

    struct FakeConnector {
        id: &'static str,
        origin: &'static str,
        paths: &'static [&'static str],
    }

    #[async_trait]
    impl SiteConnector for FakeConnector {
        fn id(&self) -> &'static str {
            self.id
        }
        fn version(&self) -> &'static str {
            "1"
        }
        fn origin(&self) -> &'static str {
            self.origin
        }
        fn allowed_paths(&self) -> &'static [&'static str] {
            self.paths
        }
        fn operation_is_idempotent(&self) -> bool {
            true
        }
        async fn check_in(
            &self,
            _credential: &SecretBytes,
            _transport: &PinnedSiteTransport,
        ) -> CheckinResult {
            CheckinResult::Succeeded {
                checked_at: chrono::Utc::now(),
            }
        }
    }

    struct FakeResolver {
        addresses: Vec<IpAddr>,
    }

    #[async_trait]
    impl SiteResolver for FakeResolver {
        async fn resolve(&self, _host: &str, _port: u16) -> Result<Vec<IpAddr>, TransportError> {
            Ok(self.addresses.clone())
        }
    }

    #[derive(Default)]
    struct FakeClient {
        calls: Mutex<Vec<(String, HttpMethod, Vec<SocketAddr>)>>,
        response: Mutex<Option<Result<RawResponse, TransportError>>>,
    }

    impl FakeClient {
        fn with_response(response: Result<RawResponse, TransportError>) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                response: Mutex::new(Some(response)),
            }
        }
        fn call_count(&self) -> usize {
            self.calls.lock().unwrap().len()
        }
    }

    #[async_trait]
    impl SiteHttpClient for FakeClient {
        async fn send(&self, request: HttpRequest<'_>) -> Result<RawResponse, TransportError> {
            self.calls.lock().unwrap().push((
                request.url.to_string(),
                request.method,
                request.addresses.to_vec(),
            ));
            self.response
                .lock()
                .unwrap()
                .take()
                .unwrap_or(Err(TransportError::NetworkUnknown))
        }
    }

    fn site(origin: &str, connector_id: Option<&str>) -> SiteEntry {
        SiteEntry {
            id: Uuid::new_v4(),
            title: "Site".into(),
            origin: Url::parse(origin).unwrap(),
            connector_id: connector_id.map(str::to_string),
            credential_ref: None,
            enabled: false,
            local_time: chrono::NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            timezone: "UTC".into(),
            state: super::super::model::SiteState::Unsupported,
            next_run: None,
            last_run: None,
            last_reason: None,
        }
    }

    fn make_transport(
        resolver: Vec<IpAddr>,
        client: Arc<FakeClient>,
    ) -> (PinnedSiteTransport, Arc<FakeClient>) {
        (
            PinnedSiteTransport::with_parts(
                "https://site.example",
                &["/checkin"],
                Arc::new(FakeResolver {
                    addresses: resolver,
                }),
                client.clone(),
            ),
            client,
        )
    }

    #[test]
    fn empty_registry_and_validation() {
        let mut registry = ConnectorRegistry::new();
        assert!(registry.is_empty());
        assert_eq!(
            registry
                .register(Arc::new(FakeConnector {
                    id: "",
                    origin: "https://site.example",
                    paths: &["/checkin"],
                }))
                .unwrap_err(),
            RegistryError::EmptyId
        );
        assert_eq!(
            registry
                .register(Arc::new(FakeConnector {
                    id: "one",
                    origin: "http://site.example",
                    paths: &["/checkin"],
                }))
                .unwrap_err(),
            RegistryError::InvalidOrigin
        );
        assert_eq!(
            registry
                .register(Arc::new(FakeConnector {
                    id: "one",
                    origin: "https://site.example",
                    paths: &["checkin"],
                }))
                .unwrap_err(),
            RegistryError::InvalidPath
        );
    }

    #[test]
    fn registry_matches_by_id_or_origin() {
        let mut registry = ConnectorRegistry::new();
        registry
            .register(Arc::new(FakeConnector {
                id: "one",
                origin: "https://site.example",
                paths: &["/checkin"],
            }))
            .unwrap();
        assert!(registry
            .connector_for_site(&site("https://site.example", None))
            .is_some());
        assert!(registry
            .connector_for_site(&site("https://site.example", Some("one")))
            .is_some());
        assert!(registry
            .connector_for_site(&site("https://site.example", Some("missing")))
            .is_none());
        assert_eq!(registry.len(), 1);
    }

    #[tokio::test]
    async fn unlisted_path_never_calls_the_client() {
        let (transport, client) = make_transport(
            vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))],
            Arc::new(FakeClient::default()),
        );
        assert_eq!(
            transport.get("/other").await.unwrap_err(),
            TransportError::PathNotAllowed
        );
        assert_eq!(client.call_count(), 0);
    }

    #[tokio::test]
    async fn private_dns_never_calls_the_client() {
        let (transport, client) = make_transport(
            vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            Arc::new(FakeClient::default()),
        );
        assert_eq!(
            transport.get("/checkin").await.unwrap_err(),
            TransportError::DnsRejected
        );
        assert_eq!(client.call_count(), 0);
    }

    #[tokio::test]
    async fn redirects_are_rejected() {
        let (transport, _client) = make_transport(
            vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))],
            Arc::new(FakeClient::with_response(Ok(RawResponse {
                status: 302,
                retry_after_seconds: None,
                body: Vec::new(),
            }))),
        );
        assert_eq!(
            transport.get("/checkin").await.unwrap_err(),
            TransportError::RedirectRejected
        );
    }

    #[tokio::test]
    async fn timeout_and_retry_after_are_propagated() {
        let (transport, _client) = make_transport(
            vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))],
            Arc::new(FakeClient::with_response(Err(TransportError::Timeout))),
        );
        assert_eq!(
            transport.get("/checkin").await.unwrap_err(),
            TransportError::Timeout
        );

        let (transport, _client) = make_transport(
            vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))],
            Arc::new(FakeClient::with_response(Ok(RawResponse {
                status: 429,
                retry_after_seconds: Some(60),
                body: b"slow down".to_vec(),
            }))),
        );
        let response = transport.get("/checkin").await.unwrap();
        assert_eq!(response.status, 429);
        assert_eq!(response.retry_after_seconds, Some(60));
    }

    #[tokio::test]
    async fn oversized_body_is_rejected() {
        let (transport, _client) = make_transport(
            vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))],
            Arc::new(FakeClient::with_response(Ok(RawResponse {
                status: 200,
                retry_after_seconds: None,
                body: vec![b'x'; MAX_BODY_BYTES + 1],
            }))),
        );
        assert_eq!(
            transport.get("/checkin").await.unwrap_err(),
            TransportError::BodyTooLarge
        );
    }

    #[tokio::test]
    async fn request_keeps_declared_origin() {
        let client = Arc::new(FakeClient::with_response(Ok(RawResponse {
            status: 200,
            retry_after_seconds: None,
            body: Vec::new(),
        })));
        let (transport, client) =
            make_transport(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))], client);
        let response = transport
            .post("/checkin", b"hello", Some("run-1"))
            .await
            .unwrap();
        assert_eq!(response.status, 200);
        let calls = client.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "https://site.example/checkin");
        assert_eq!(calls[0].1, HttpMethod::Post);
    }

    #[tokio::test]
    async fn tls_hostname_is_kept_while_the_resolved_address_is_pinned() {
        let pinned = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
        let client = Arc::new(FakeClient::with_response(Ok(RawResponse {
            status: 200,
            retry_after_seconds: None,
            body: Vec::new(),
        })));
        let (transport, client) = make_transport(vec![pinned], client);
        transport.get("/checkin").await.unwrap();
        let calls = client.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        // TLS hostname verification uses the URL host, never the pinned IP.
        assert_eq!(calls[0].0, "https://site.example/checkin");
        assert_eq!(
            calls[0].2,
            vec![SocketAddr::new(pinned, 443)],
            "the verified resolution must be the connection address"
        );
    }

    #[test]
    fn public_ip_screen_rejects_reserved_ranges() {
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "169.254.1.1",
            "192.0.2.1",
            "198.51.100.1",
            "203.0.113.1",
            "::1",
            "fc00::1",
            "fe80::1",
        ] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_public_ip("93.184.216.34".parse().unwrap()));
    }
}
