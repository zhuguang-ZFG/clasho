//! One-shot managed channel trial request.
//!
//! The trial uses the user's resolved call token on the ordinary NewAPI relay
//! path, with the managed backend's admin-only `token-channelId` pin. The
//! backend enforces the pin and managed mode forces one attempt and no
//! channel auto-disable. This module only builds and reads that request; it
//! never falls back to the root credential or another reference.

use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use rustls::StreamOwned;
use serde::Serialize;
use serde_json::Value;
use zeroize::Zeroizing;

use super::channel_credential::SecretBytes;
use super::tls;

pub(crate) const TRIAL_TIMEOUT: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const READ_POLL: Duration = Duration::from_millis(500);
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_PROMPT_BYTES: usize = 4 * 1024;
pub(crate) const MAX_OUTPUT_TOKENS: u32 = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TrialTarget {
    pub port: u16,
    pub pin: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChannelTrialRequest {
    pub channel_id: i64,
    pub model: String,
    pub prompt: String,
    pub stream: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum ChannelTrialEvent {
    Started {
        request_id: Option<String>,
    },
    FirstText {
        elapsed_ms: i64,
    },
    Delta {
        text: String,
    },
    Completed {
        request_id: Option<String>,
        upstream_model: Option<String>,
        first_text_ms: Option<i64>,
    },
    Failed {
        code: String,
    },
    Cancelled,
}

pub(crate) fn validate_request(request: &ChannelTrialRequest) -> Result<(), &'static str> {
    if request.channel_id <= 0 {
        return Err("invalid_channel_id");
    }
    if request.model.is_empty()
        || request.model.len() > 128
        || request.model.chars().any(char::is_control)
    {
        return Err("invalid_channel_test_model");
    }
    if request.prompt.is_empty() || request.prompt.len() > MAX_PROMPT_BYTES {
        return Err("invalid_trial_prompt");
    }
    Ok(())
}

fn build_request(
    target: TrialTarget,
    token: &SecretBytes,
    request: &ChannelTrialRequest,
) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    validate_request(request)?;
    let token = std::str::from_utf8(token.expose()).map_err(|_| "invalid_credential")?;
    if token.is_empty() || !token.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        return Err("invalid_credential");
    }
    let authorization = Zeroizing::new(format!("Bearer {token}-{}", request.channel_id));
    if authorization.len() > 2048 {
        return Err("invalid_credential");
    }
    let body = serde_json::json!({
        "model": request.model,
        "messages": [{"role": "user", "content": request.prompt}],
        "max_tokens": MAX_OUTPUT_TOKENS,
        "stream": request.stream,
    });
    let body = serde_json::to_vec(&body).map_err(|_| "invalid_trial_request")?;
    let mut wire = Zeroizing::new(Vec::with_capacity(body.len() + 512));
    wire.extend_from_slice(b"POST /v1/chat/completions HTTP/1.0\r\n");
    wire.extend_from_slice(format!("Host: 127.0.0.1:{}\r\n", target.port).as_bytes());
    wire.extend_from_slice(b"Authorization: ");
    wire.extend_from_slice(authorization.as_bytes());
    wire.extend_from_slice(b"\r\n");
    wire.extend_from_slice(b"Content-Type: application/json\r\n");
    if request.stream {
        wire.extend_from_slice(b"Accept: text/event-stream\r\n");
    }
    wire.extend_from_slice(format!("Content-Length: {}\r\n", body.len()).as_bytes());
    wire.extend_from_slice(b"Connection: close\r\n\r\n");
    wire.extend_from_slice(&body);
    Ok(wire)
}

fn read_with_deadline(
    stream: &mut StreamOwned<rustls::ClientConnection, TcpStream>,
    buffer: &mut [u8],
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Option<usize>, &'static str> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        if Instant::now() >= deadline {
            return Err("timeout");
        }
        match stream.read(buffer) {
            Ok(0) => return Ok(Some(0)),
            Ok(count) => return Ok(Some(count)),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => return Err("stream_interrupted"),
        }
    }
}

fn header_value<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn failure_code(status: u16) -> &'static str {
    match status {
        401 | 403 => "credential_not_authorized",
        429 => "upstream_rate_limited",
        400 => "upstream_rejected",
        500..=599 => "upstream_unavailable",
        _ => "upstream_rejected",
    }
}

fn read_body(
    stream: &mut StreamOwned<rustls::ClientConnection, TcpStream>,
    initial: &[u8],
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Option<Vec<u8>>, &'static str> {
    let mut body = initial.to_vec();
    let mut block = [0_u8; 4096];
    loop {
        if body.len() > MAX_BODY_BYTES {
            return Err("stream_interrupted");
        }
        match read_with_deadline(stream, &mut block, deadline, cancel)? {
            None => return Ok(None),
            Some(0) => return Ok(Some(body)),
            Some(count) => body.extend_from_slice(&block[..count]),
        }
    }
}

fn emit_text(
    text: &str,
    started: &mut Option<Instant>,
    first_text_ms: &mut Option<i64>,
    emit: &mut impl FnMut(ChannelTrialEvent) -> bool,
) -> bool {
    if text.is_empty() {
        return true;
    }
    if first_text_ms.is_none() {
        if let Some(start) = started {
            let elapsed = start.elapsed().as_millis().min(i64::MAX as u128) as i64;
            *first_text_ms = Some(elapsed);
            if !emit(ChannelTrialEvent::FirstText {
                elapsed_ms: elapsed,
            }) {
                return false;
            }
        }
    }
    emit(ChannelTrialEvent::Delta {
        text: text.to_owned(),
    })
}

fn handle_stream_line(
    line: &str,
    started: &mut Option<Instant>,
    first_text_ms: &mut Option<i64>,
    upstream_model: &mut Option<String>,
    emit: &mut impl FnMut(ChannelTrialEvent) -> bool,
) -> Result<bool, &'static str> {
    let Some(payload) = line.trim_end_matches('\r').strip_prefix("data:") else {
        return Ok(true);
    };
    let payload = payload.trim();
    if payload == "[DONE]" {
        return Ok(false);
    }
    if payload.is_empty() {
        return Ok(true);
    }
    let value: Value = serde_json::from_str(payload).map_err(|_| "stream_interrupted")?;
    if let Some(model) = value.get("model").and_then(Value::as_str) {
        if !model.is_empty() {
            *upstream_model = Some(model.to_owned());
        }
    }
    if let Some(error) = value.get("error") {
        if !error.is_null() {
            return Err("upstream_rejected");
        }
    }
    if let Some(text) = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("delta"))
        .and_then(|delta| delta.get("content"))
        .and_then(Value::as_str)
    {
        if !emit_text(text, started, first_text_ms, emit) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn parse_non_stream(
    body: &[u8],
    started: &mut Option<Instant>,
    first_text_ms: &mut Option<i64>,
    upstream_model: &mut Option<String>,
    emit: &mut impl FnMut(ChannelTrialEvent) -> bool,
) -> Result<(), &'static str> {
    let value: Value = serde_json::from_slice(body).map_err(|_| "stream_interrupted")?;
    if !value.get("error").is_none_or(Value::is_null) {
        return Err("upstream_rejected");
    }
    if let Some(model) = value.get("model").and_then(Value::as_str) {
        if !model.is_empty() {
            *upstream_model = Some(model.to_owned());
        }
    }
    if let Some(text) = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message"))
        .and_then(|message| message.get("content"))
        .and_then(Value::as_str)
    {
        if !emit_text(text, started, first_text_ms, emit) {
            return Err("cancelled");
        }
    }
    Ok(())
}

pub(crate) fn send(
    target: TrialTarget,
    token: &SecretBytes,
    request: &ChannelTrialRequest,
    cancel: &AtomicBool,
    mut emit: impl FnMut(ChannelTrialEvent) -> bool,
) -> Result<(), &'static str> {
    let wire = build_request(target, token, request)?;
    let config = tls::client_config(target.pin).map_err(|_| "upstream_unavailable")?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, target.port));
    let socket = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)
        .map_err(|_| "upstream_unavailable")?;
    socket
        .set_read_timeout(Some(READ_POLL))
        .map_err(|_| "upstream_unavailable")?;
    socket
        .set_write_timeout(Some(CONNECT_TIMEOUT))
        .map_err(|_| "upstream_unavailable")?;
    let name = rustls::pki_types::ServerName::IpAddress(Ipv4Addr::LOCALHOST.into());
    let connection = rustls::ClientConnection::new(std::sync::Arc::new(config), name)
        .map_err(|_| "upstream_unavailable")?;
    let mut stream = StreamOwned::new(connection, socket);
    stream
        .write_all(&wire)
        .map_err(|_| "upstream_unavailable")?;
    let deadline = Instant::now() + TRIAL_TIMEOUT;
    let started = Some(Instant::now());
    let mut buffer = Vec::new();
    let mut block = [0_u8; 4096];
    let header_end = loop {
        if buffer.len() > MAX_HEADER_BYTES {
            return Err("upstream_unavailable");
        }
        match read_with_deadline(&mut stream, &mut block, deadline, cancel)? {
            None => {
                let _ = emit(ChannelTrialEvent::Cancelled);
                return Ok(());
            }
            Some(0) => return Err("upstream_unavailable"),
            Some(count) => buffer.extend_from_slice(&block[..count]),
        }
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break position;
        }
    };
    let headers = std::str::from_utf8(&buffer[..header_end]).map_err(|_| "upstream_unavailable")?;
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or("upstream_unavailable")?;
    let request_id = header_value(headers, "x-oneapi-request-id").map(str::to_owned);
    if status != 200 {
        let _ = emit(ChannelTrialEvent::Failed {
            code: failure_code(status).to_string(),
        });
        return Ok(());
    }
    if !emit(ChannelTrialEvent::Started {
        request_id: request_id.clone(),
    }) {
        let _ = emit(ChannelTrialEvent::Cancelled);
        return Ok(());
    }
    let initial = buffer[header_end + 4..].to_vec();
    let mut started = started;
    let mut first_text_ms = None;
    let mut upstream_model = None;
    if request.stream {
        let mut pending = initial;
        loop {
            let end = pending.iter().position(|byte| *byte == b'\n');
            let line = if let Some(end) = end {
                let line = pending.drain(..=end).collect::<Vec<_>>();
                String::from_utf8(line).map_err(|_| "stream_interrupted")?
            } else {
                match read_with_deadline(&mut stream, &mut block, deadline, cancel)? {
                    None => {
                        let _ = emit(ChannelTrialEvent::Cancelled);
                        return Ok(());
                    }
                    Some(0) => {
                        return Err("stream_interrupted");
                    }
                    Some(count) => {
                        pending.extend_from_slice(&block[..count]);
                        continue;
                    }
                }
            };
            if line.trim().is_empty() {
                continue;
            }
            if !handle_stream_line(
                &line,
                &mut started,
                &mut first_text_ms,
                &mut upstream_model,
                &mut emit,
            )? {
                break;
            }
        }
    } else {
        let body = read_body(&mut stream, &initial, deadline, cancel)?;
        let Some(body) = body else {
            let _ = emit(ChannelTrialEvent::Cancelled);
            return Ok(());
        };
        if body.len() > MAX_BODY_BYTES {
            return Err("stream_interrupted");
        }
        parse_non_stream(
            &body,
            &mut started,
            &mut first_text_ms,
            &mut upstream_model,
            &mut emit,
        )?;
    }
    let _ = emit(ChannelTrialEvent::Completed {
        request_id,
        upstream_model,
        first_text_ms,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(stream: bool) -> ChannelTrialRequest {
        ChannelTrialRequest {
            channel_id: 7,
            model: "gpt-4o-mini".to_string(),
            prompt: "hello".to_string(),
            stream,
        }
    }

    #[test]
    fn request_is_single_attempt_with_the_channel_pin_and_capped_output() {
        let token = SecretBytes::new(b"sk-test".to_vec()).expect("secret");
        let wire = build_request(
            TrialTarget {
                port: 1234,
                pin: [0; 32],
            },
            &token,
            &request(true),
        )
        .expect("wire");
        let text = String::from_utf8(wire.to_vec()).expect("utf8");
        assert!(text.contains("Authorization: Bearer sk-test-7\r\n"));
        assert!(text.contains("\"max_tokens\":128"));
        assert!(text.contains("\"stream\":true"));
        assert!(text.contains("Accept: text/event-stream"));
    }

    #[test]
    fn validation_rejects_oversized_prompts_and_control_characters() {
        let mut value = request(false);
        value.prompt = "x".repeat(MAX_PROMPT_BYTES + 1);
        assert_eq!(validate_request(&value), Err("invalid_trial_prompt"));
        value.prompt = "hello".to_string();
        value.model = "bad\nmodel".to_string();
        assert_eq!(validate_request(&value), Err("invalid_channel_test_model"));
        value.model = "gpt-4o-mini".to_string();
        value.channel_id = 0;
        assert_eq!(validate_request(&value), Err("invalid_channel_id"));
    }

    #[test]
    fn stream_lines_emit_first_text_then_deltas() {
        let mut started = Some(Instant::now());
        let mut first = None;
        let mut model = None;
        let mut events = Vec::new();
        let mut emit = |event| {
            events.push(event);
            true
        };
        let line = format!(
            "data: {}\n",
            json!({"model":"gpt-4o-mini","choices":[{"delta":{"content":"ok"}}]})
        );
        assert!(
            handle_stream_line(&line, &mut started, &mut first, &mut model, &mut emit)
                .expect("line")
        );
        let line = format!("data: {}\n", json!({"choices":[{"delta":{"content":"!"}}]}));
        assert!(
            handle_stream_line(&line, &mut started, &mut first, &mut model, &mut emit)
                .expect("line")
        );
        assert_eq!(model.as_deref(), Some("gpt-4o-mini"));
        assert!(first.is_some());
        assert!(events
            .iter()
            .any(|event| matches!(event, ChannelTrialEvent::FirstText { .. })));
        assert_eq!(
            events
                .iter()
                .filter_map(|event| match event {
                    ChannelTrialEvent::Delta { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            vec!["ok", "!"]
        );
    }

    #[test]
    fn non_stream_body_is_parsed_without_echoing_errors() {
        let mut started = Some(Instant::now());
        let mut first = None;
        let mut model = None;
        let mut events = Vec::new();
        let mut emit = |event| {
            events.push(event);
            true
        };
        parse_non_stream(
            br#"{"model":"gpt-4o-mini","choices":[{"message":{"content":"ok"}}]}"#,
            &mut started,
            &mut first,
            &mut model,
            &mut emit,
        )
        .expect("body");
        assert_eq!(model.as_deref(), Some("gpt-4o-mini"));
        assert!(first.is_some());
        assert!(matches!(events.last(), Some(ChannelTrialEvent::Delta { text }) if text == "ok"));
    }
}
