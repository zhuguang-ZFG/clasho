//! The private reader origin is handled in this controller; it never resolves over HTTP.

use std::{borrow::Cow, cell::RefCell, collections::HashMap};

use tauri::{
    http::{header, Method, Request, Response, StatusCode, Uri},
    Webview,
};
use uuid::Uuid;
use webview2_com::{
    take_pwstr,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2Deferral, ICoreWebView2Environment,
        ICoreWebView2WebResourceRequest, ICoreWebView2WebResourceRequestedEventArgs,
        ICoreWebView2WebResourceRequestedEventArgs2, ICoreWebView2WebResourceResponse,
        ICoreWebView2_22, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT,
    },
    WebResourceRequestedEventHandler,
};
use windows::{
    core::{w, Interface, Result, BOOL, HSTRING, PWSTR},
    Win32::{
        Foundation::{E_INVALIDARG, E_OUTOFMEMORY},
        System::Com::IStream,
        UI::Shell::SHCreateMemStream,
    },
};

use super::{
    file_ipc::{self, Body, Failure},
    files::FileError,
    serve, stream, FAILED_PATH, READY_PATH,
};

// Metadata only. Reserve room for close even if reads, identities and the picker are queued.
const PENDING_WORK: usize = 48;
const PENDING_CLOSE: usize = 12;
const MAX_REQUEST_BODY: usize = 512;

thread_local! {
    static REPLIES: RefCell<HashMap<Uuid, Replies>> = RefCell::default();
}

#[derive(Default)]
struct Replies {
    next: u64,
    pending: HashMap<u64, Reply>,
}

struct Reply {
    environment: ICoreWebView2Environment,
    args: ICoreWebView2WebResourceRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
    close: bool,
}

impl Reply {
    fn send(self, result: std::result::Result<Body, FileError>) {
        let send = || -> Result<()> {
            let response = match result {
                Ok(Body::Read(block)) => {
                    if !block.is_open() {
                        file_error(&self.environment, FileError::SessionClosed)?
                    } else {
                        let headers = HSTRING::from(format!("Content-Type: application/octet-stream\r\nContent-Length: {}\r\nCache-Control: no-store\r\nCross-Origin-Resource-Policy: same-origin\r\nX-Content-Type-Options: nosniff\r\n", block.len()));
                        unsafe {
                            self.environment.CreateWebResourceResponse(
                                &stream::response_stream(block),
                                200,
                                w!("OK"),
                                &headers,
                            )?
                        }
                    }
                }
                Ok(Body::Json(body)) => {
                    response(&self.environment, json(StatusCode::OK, body.into_bytes()))?
                }
                Err(error) => file_error(&self.environment, error)?,
            };
            unsafe { self.args.SetResponse(&response) }
        };
        let sent = send();
        let completed = unsafe { self.deferral.Complete() };
        if let Err(error) = sent.and(completed) {
            log::debug!("Cannot complete private reader response: {error}");
        }
    }
}

pub(super) fn cancel(mount: Uuid) {
    let replies = REPLIES.with_borrow_mut(|replies| replies.remove(&mount));
    if let Some(replies) = replies {
        for reply in replies.pending.into_values() {
            reply.send(Err(FileError::SessionClosed));
        }
    }
}

fn complete(mount: Uuid, id: u64, body: std::result::Result<Body, FileError>) {
    let reply = REPLIES.with_borrow_mut(|replies| replies.get_mut(&mount)?.pending.remove(&id));
    if let Some(reply) = reply {
        reply.send(body);
    }
}

pub(super) fn reader_uri(uri: &Uri) -> bool {
    uri.scheme_str() == Some("https")
        && uri.authority().is_some_and(|authority| {
            authority
                .as_str()
                .eq_ignore_ascii_case("clasho-reader.localhost")
                || authority
                    .as_str()
                    .eq_ignore_ascii_case("clasho-reader.localhost:443")
        })
}

fn json(status: StatusCode, bytes: Vec<u8>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_LENGTH, bytes.len())
        .header(header::CACHE_CONTROL, "no-store")
        .header("Cross-Origin-Resource-Policy", "same-origin")
        .header("X-Content-Type-Options", "nosniff")
        .body(Cow::Owned(bytes))
        .expect("constant reader IPC response headers")
}

fn file_error(
    environment: &ICoreWebView2Environment,
    error: FileError,
) -> Result<ICoreWebView2WebResourceResponse> {
    let status = match error {
        FileError::AccessDenied => StatusCode::FORBIDDEN,
        FileError::SessionClosed => StatusCode::GONE,
        FileError::Busy => StatusCode::TOO_MANY_REQUESTS,
        _ => StatusCode::BAD_REQUEST,
    };
    let body = serde_json::to_vec(&Failure::from(error)).expect("serializable reader error");
    response(environment, json(status, body))
}

fn response(
    environment: &ICoreWebView2Environment,
    reply: Response<Cow<'static, [u8]>>,
) -> Result<ICoreWebView2WebResourceResponse> {
    use std::fmt::Write as _;

    let (parts, body) = reply.into_parts();
    let mut headers = String::new();
    for (name, value) in &parts.headers {
        write!(
            headers,
            "{}: {}\r\n",
            name,
            value.to_str().expect("ASCII reader response header")
        )
        .unwrap();
    }
    let stream = if body.is_empty() {
        None
    } else {
        Some(unsafe { SHCreateMemStream(Some(&body)) }.ok_or(E_OUTOFMEMORY)?)
    };
    unsafe {
        environment.CreateWebResourceResponse(
            stream.as_ref(),
            i32::from(parts.status.as_u16()),
            &HSTRING::from(parts.status.canonical_reason().unwrap_or("Reader")),
            &HSTRING::from(headers),
        )
    }
}

fn request(
    native: &ICoreWebView2WebResourceRequest,
    uri: Uri,
    has_body: bool,
) -> Result<Request<Vec<u8>>> {
    let mut method = PWSTR::null();
    unsafe {
        native.Method(&mut method)?;
    }
    let method = take_pwstr(method)
        .parse::<Method>()
        .map_err(|_| E_INVALIDARG)?;
    let mut builder = Request::builder().uri(uri);
    if has_body && method == Method::POST {
        // Keep duplicates so origin validation can reject ambiguous input.
        let iterator = unsafe { native.Headers()?.GetIterator()? };
        let mut has_header = BOOL::default();
        unsafe {
            iterator.HasCurrentHeader(&mut has_header)?;
        }
        while has_header.as_bool() {
            let (mut name, mut value) = (PWSTR::null(), PWSTR::null());
            unsafe {
                iterator.GetCurrentHeader(&mut name, &mut value)?;
                let name = take_pwstr(name);
                let value = take_pwstr(value);
                if name.eq_ignore_ascii_case("origin") {
                    builder = builder.header(header::ORIGIN, value);
                }
                iterator.MoveNext(&mut has_header)?;
            }
        }
    }
    let body = if has_body && method == Method::POST {
        if let Ok(input) = unsafe { native.Content() } {
            let mut bytes = [0u8; MAX_REQUEST_BODY + 1];
            let mut length = 0;
            while length < bytes.len() {
                let mut count = 0;
                unsafe {
                    input
                        .Read(
                            bytes[length..].as_mut_ptr().cast(),
                            (bytes.len() - length) as u32,
                            Some(&mut count),
                        )
                        .ok()?;
                }
                if count == 0 {
                    break;
                }
                length += count as usize;
            }
            if length > MAX_REQUEST_BODY {
                return Err(E_INVALIDARG.into());
            }
            bytes[..length].to_vec()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    builder
        .method(method)
        .body(body)
        .map_err(|_| E_INVALIDARG.into())
}

pub(super) fn install(
    view: Webview,
    mount: Uuid,
    core: &ICoreWebView2,
    environment: ICoreWebView2Environment,
) -> Result<()> {
    let blocked = unsafe {
        environment.CreateWebResourceResponse(
            None::<&IStream>,
            403,
            w!("Blocked"),
            w!("Cache-Control: no-store\r\n"),
        )?
    };
    let mut token = 0;
    unsafe {
        core.cast::<ICoreWebView2_22>()?
            .AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                // Fail closed even if WebView2 cannot provide request metadata.
                args.SetResponse(&blocked)?;
                let native = args.Request()?;
                let mut raw = PWSTR::null();
                native.Uri(&mut raw)?;
                let raw = take_pwstr(raw);
                let Ok(uri) = raw.parse::<Uri>() else {
                    return Ok(());
                };
                if !reader_uri(&uri) {
                    return Ok(());
                }
                let ipc = uri.path().starts_with(file_ipc::PREFIX);
                let close = uri.path().strip_prefix(file_ipc::PREFIX) == Some("reader_close");
                let has_body = ipc || matches!(uri.path(), READY_PATH | FAILED_PATH);
                if has_body {
                    let mut source = Default::default();
                    args.cast::<ICoreWebView2WebResourceRequestedEventArgs2>()?
                        .RequestedSourceKind(&mut source)?;
                    if source != COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT {
                        return Ok(());
                    }
                }
                let request = match request(&native, uri, has_body) {
                    Ok(request) => request,
                    Err(_) => return Ok(()),
                };
                if !ipc {
                    // A response always intercepts the request, including unknown local paths.
                    return match response(&environment, serve(&view, &request)) {
                        Ok(response) => args.SetResponse(&response),
                        Err(_) => Ok(()),
                    };
                }
                let key = REPLIES.with_borrow_mut(|mounts| {
                    let replies = mounts.entry(mount).or_default();
                    let count = replies
                        .pending
                        .values()
                        .filter(|pending| pending.close == close)
                        .count();
                    if count == if close { PENDING_CLOSE } else { PENDING_WORK } {
                        return None;
                    }
                    replies.next += 1;
                    Some(replies.next)
                });
                let Some(key) = key else {
                    return args.SetResponse(&file_error(&environment, FileError::Busy)?);
                };
                let deferral = args.GetDeferral()?;
                REPLIES.with_borrow_mut(|mounts| {
                    mounts
                        .get_mut(&mount)
                        .expect("reader transport generation")
                        .pending
                        .insert(
                            key,
                            Reply {
                                environment: environment.clone(),
                                args,
                                deferral,
                                close,
                            },
                        );
                });
                file_ipc::dispatch(&view, request, move |body| complete(mount, key, body));
                Ok(())
            })),
            &mut token,
        )
    }
}
