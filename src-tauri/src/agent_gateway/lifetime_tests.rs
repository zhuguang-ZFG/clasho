//! Pending-review regressions for gateway response lifetime and cancellation.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::tempdir;

const TEXT: &str =
    "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"},\"finish_reason\":null}]}\n\n";
const TEXT_DONE: &str = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"},\"finish_reason\":null}]}\n\ndata: [DONE]\n\n";

async fn upstream(
    frames: Vec<&'static str>,
    heartbeat: bool,
) -> (std::net::SocketAddr, Arc<AtomicUsize>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let observed = count.clone();
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move || {
            let frames = frames.clone();
            let count = observed.clone();
            async move {
                count.fetch_add(1, Ordering::SeqCst);
                let initial = futures::stream::iter(
                    frames
                        .into_iter()
                        .map(|s| Ok::<_, io::Error>(Bytes::from_static(s.as_bytes()))),
                );
                let tail = futures::stream::unfold(heartbeat, |heartbeat| async move {
                    if !heartbeat {
                        return None;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    Some((
                        Ok::<_, io::Error>(Bytes::from_static(b": heartbeat\n\n")),
                        heartbeat,
                    ))
                });
                let mut response = Response::new(Body::from_stream(initial.chain(tail)));
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/event-stream"),
                );
                response
            }
        }),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (addr, count, task)
}

async fn error_upstream(
    status: u16,
    body: &'static str,
    retry_after: Option<&'static str>,
) -> (std::net::SocketAddr, Arc<AtomicUsize>, JoinHandle<()>) {
    let values = retry_after.map(|value| vec![value]).unwrap_or_default();
    error_upstream_with(status, body, values).await
}

async fn error_upstream_with(
    status: u16,
    body: &'static str,
    retry_after: Vec<&'static str>,
) -> (std::net::SocketAddr, Arc<AtomicUsize>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let observed = count.clone();
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move || {
            let count = observed.clone();
            let retry_after = retry_after.clone();
            async move {
                count.fetch_add(1, Ordering::SeqCst);
                let mut response = Response::builder()
                    .status(StatusCode::from_u16(status).unwrap())
                    .body(Body::from(body))
                    .unwrap();
                for value in &retry_after {
                    response
                        .headers_mut()
                        .append(header::RETRY_AFTER, HeaderValue::from_static(value));
                }
                response
            }
        }),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (addr, count, task)
}

#[tokio::test]
async fn upstream_error_body_is_not_forwarded_to_the_agent() {
    const PRIVATE_BODY: &str = "synthetic-upstream-detail";
    let (addr, count, upstream) = error_upstream(500, PRIVATE_BODY, None).await;
    let temp = tempdir().unwrap();
    let config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    let response = send(&gateway, key.secret()).await;
    let status = response.status();
    let body = response.text().await.unwrap();

    assert!(
        !body.contains(PRIVATE_BODY),
        "upstream error details must be redacted"
    );
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["error"]["code"], "upstream_rejected");
    assert_eq!(count.load(Ordering::SeqCst), 1);
    upstream.abort();
}

#[tokio::test]
async fn rate_limit_keeps_only_a_valid_retry_after_header() {
    const PRIVATE_BODY: &str = "synthetic-rate-limit-detail";
    let (addr, count, upstream) = error_upstream(429, PRIVATE_BODY, Some("30")).await;
    let temp = tempdir().unwrap();
    let config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    let response = send(&gateway, key.secret()).await;
    let status = response.status();
    let retry_after = response
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = response.text().await.unwrap();

    assert!(
        !body.contains(PRIVATE_BODY),
        "upstream error details must be redacted"
    );
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(retry_after.as_deref(), Some("30"));
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["error"]["code"], "rate_limited");
    assert_eq!(count.load(Ordering::SeqCst), 1);
    upstream.abort();
}

#[tokio::test]
async fn rate_limit_drops_unparseable_retry_after() {
    let (addr, _count, upstream) =
        error_upstream(429, "private-limit-body", Some("tomorrow")).await;
    let temp = tempdir().unwrap();
    let config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    let response = send(&gateway, key.secret()).await;

    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(response.headers().get(header::RETRY_AFTER).is_none());
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["error"]["code"], "rate_limited");
    upstream.abort();
}

#[tokio::test]
async fn rate_limit_drops_duplicate_retry_after_values() {
    let (addr, count, upstream) =
        error_upstream_with(429, "private-limit-body", vec!["30", "60"]).await;
    let temp = tempdir().unwrap();
    let config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    let response = send(&gateway, key.secret()).await;

    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(response.headers().get(header::RETRY_AFTER).is_none());
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["error"]["code"], "rate_limited");
    assert_eq!(count.load(Ordering::SeqCst), 1);
    upstream.abort();
}

#[tokio::test]
async fn upstream_auth_failures_map_to_a_safe_bad_gateway() {
    for status in [401, 403] {
        const PRIVATE_BODY: &str = "synthetic-upstream-auth-detail";
        let (addr, count, upstream) = error_upstream(status, PRIVATE_BODY, None).await;
        let temp = tempdir().unwrap();
        let config = GatewayConfig::new(
            Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
            Some(temp.path().to_owned()),
        )
        .unwrap();
        let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
        let key = gateway.issue(request_grant()).unwrap();
        let response = send(&gateway, key.secret()).await;
        let mapped = response.status();
        let body = response.text().await.unwrap();

        assert_eq!(mapped, StatusCode::BAD_GATEWAY, "status {status}");
        assert!(
            !body.contains(PRIVATE_BODY),
            "status {status} leaked details"
        );
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["error"]["code"], "upstream_auth_failed");
        assert_eq!(count.load(Ordering::SeqCst), 1);
        upstream.abort();
    }
}

#[tokio::test]
async fn rate_limit_preserves_a_valid_http_date_retry_after() {
    const RETRY_AFTER: &str = "Sun, 06 Nov 1994 08:49:37 GMT";
    let (addr, count, upstream) =
        error_upstream(429, "synthetic-rate-limit-detail", Some(RETRY_AFTER)).await;
    let temp = tempdir().unwrap();
    let config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    let response = send(&gateway, key.secret()).await;
    let retry_after = response
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body: Value = response.json().await.unwrap();

    assert_eq!(retry_after.as_deref(), Some(RETRY_AFTER));
    assert_eq!(body["error"]["code"], "rate_limited");
    assert_eq!(count.load(Ordering::SeqCst), 1);
    upstream.abort();
}

#[test]
fn retry_after_accepts_only_canonical_legal_forms() {
    for accepted in ["0", "30", "Sun, 06 Nov 1994 08:49:37 GMT"] {
        assert!(
            valid_retry_after(&HeaderValue::from_str(accepted).unwrap()),
            "expected {accepted:?} to be accepted"
        );
    }
    for rejected in [
        "tomorrow",
        "-1",
        "+30",
        " 30",
        "30 ",
        "Sun, 06 Nov 1994 08:49:37 UTC",
        "Sunday, 06 Nov 1994 08:49:37 GMT",
        "Sun, 31 Feb 1994 08:49:37 GMT",
        "Sun, 06 Nov 1994 08:49:37",
    ] {
        assert!(
            !valid_retry_after(&HeaderValue::from_str(rejected).unwrap()),
            "expected {rejected:?} to be dropped"
        );
    }
    assert!(
        !valid_retry_after(&HeaderValue::from_bytes(b"\xff").unwrap()),
        "non-UTF8 header bytes must be dropped"
    );
}

fn request_grant() -> CallerGrant {
    CallerGrant {
        profile_id: "lifetime-test".into(),
        route_revision: "route-1".into(),
        models: vec!["clasho-chat".into()],
    }
}

async fn send(gateway: &AgentGateway, secret: &str) -> reqwest::Response {
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("{}/v1/chat/completions", gateway.base_url()))
        .bearer_auth(secret)
        .json(&json!({"model":"clasho-chat", "stream":true, "messages":[]}))
        .send()
        .await
        .unwrap()
}

fn last_evidence(root: &Path) -> Value {
    let text =
        fs::read_to_string(root.join(format!("{}.jsonl", Utc::now().format("%Y-%m-%d")))).unwrap();
    serde_json::from_str(text.trim().lines().last().unwrap()).unwrap()
}

#[tokio::test]
async fn eof_after_content_is_a_transport_failure_not_success() {
    let (addr, count, upstream) = upstream(vec![TEXT], false).await;
    let temp = tempdir().unwrap();
    let config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    let response = send(&gateway, key.secret()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().contains_key("x-convia-request-id"));
    assert!(
        response.bytes().await.is_err(),
        "a truncated SSE must not look like normal HTTP completion"
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(last_evidence(temp.path())["outcome"], "stream_interrupted");
    upstream.abort();
}

#[tokio::test]
async fn terminal_in_first_chunk_is_preserved() {
    let (addr, count, upstream) = upstream(vec![TEXT_DONE], false).await;
    let temp = tempdir().unwrap();
    let config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    assert_eq!(
        send(&gateway, key.secret()).await.text().await.unwrap(),
        TEXT_DONE
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
    upstream.abort();
}

#[tokio::test]
async fn heartbeat_does_not_reset_stream_idle_deadline() {
    let (addr, count, upstream) = upstream(vec![TEXT], true).await;
    let temp = tempdir().unwrap();
    let mut config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    config.stream_idle_timeout = Duration::from_millis(120);
    config.total_timeout = Duration::from_secs(2);
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    let response = send(&gateway, key.secret()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let result = tokio::time::timeout(Duration::from_secs(2), response.bytes()).await;
    assert!(
        result.is_ok(),
        "the gateway must close an idle stream before the probe deadline"
    );
    assert!(result.unwrap().is_err());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let evidence = last_evidence(temp.path());
    assert_eq!(evidence["outcome"], "timeout");
    assert_eq!(evidence["timeoutPhase"], "stream_idle");
    upstream.abort();
}

#[tokio::test]
async fn total_deadline_wins_over_a_longer_idle_deadline() {
    let (addr, count, upstream) = upstream(vec![TEXT], true).await;
    let temp = tempdir().unwrap();
    let mut config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    config.stream_idle_timeout = Duration::from_secs(2);
    config.total_timeout = Duration::from_millis(120);
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    let response = send(&gateway, key.secret()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let result = tokio::time::timeout(Duration::from_secs(2), response.bytes()).await;
    assert!(
        result.is_ok(),
        "the absolute deadline must close the stream before the probe deadline"
    );
    assert!(result.unwrap().is_err());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let evidence = last_evidence(temp.path());
    assert_eq!(evidence["outcome"], "timeout");
    assert_eq!(evidence["timeoutPhase"], "total");
    upstream.abort();
}

#[tokio::test]
async fn dropping_the_client_records_cancellation_and_releases_the_stream() {
    let (addr, count, upstream) = upstream(vec![TEXT], true).await;
    let temp = tempdir().unwrap();
    let config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    let response = send(&gateway, key.secret()).await;
    let mut body = response.bytes_stream();
    assert!(body.next().await.unwrap().is_ok());
    drop(body);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let cancelled = tokio::time::timeout(Duration::from_millis(500), async {
        loop {
            let evidence = last_evidence(temp.path());
            if evidence["outcome"] == "client_cancelled" {
                break evidence;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("dropping the response body should be observed promptly");
    assert_eq!(cancelled["delivery"], "cancelled");
    upstream.abort();
}

#[tokio::test]
async fn request_body_read_is_bounded_by_total_deadline_before_forwarding() {
    let (addr, count, upstream) = upstream(vec![TEXT], false).await;
    let temp = tempdir().unwrap();
    let mut config = GatewayConfig::new(
        Some(Url::parse(&format!("http://{addr}/v1")).unwrap()),
        Some(temp.path().to_owned()),
    )
    .unwrap();
    config.total_timeout = Duration::from_millis(120);
    let gateway = AgentGateway::start(config, "127.0.0.1:0").await.unwrap();
    let key = gateway.issue(request_grant()).unwrap();
    let body =
        reqwest::Body::wrap_stream(futures::stream::pending::<Result<Bytes, std::io::Error>>());
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("{}/v1/chat/completions", gateway.base_url()))
        .bearer_auth(key.secret())
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["error"]["code"], "request_timeout");
    assert_eq!(count.load(Ordering::SeqCst), 0);
    let evidence = last_evidence(temp.path());
    assert_eq!(evidence["delivery"], "not_sent");
    assert_eq!(evidence["timeoutPhase"], "total");
    upstream.abort();
}
