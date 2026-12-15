//! The isolated WebView2 document is the only caller of this typed transport.

use std::{
    path::PathBuf,
    sync::{Arc, LazyLock},
};

use serde::{Deserialize, Serialize};
use tauri::{
    async_runtime::{spawn, spawn_blocking},
    http::{HeaderMap, HeaderValue, Method, Request},
    ipc::{CallbackFn, InvokeBody, InvokeResponse, InvokeResponseBody, Request as InvokeHeaders},
    webview::InvokeRequest,
    Manager, Webview, Window,
};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::{oneshot, Semaphore};
use uuid::Uuid;

use crate::sync_utils::MutexExt;

use super::{
    files::{self, FileError, Files, PickKind, ReadBlock, Session},
    page_url, post, trusted_origin, Phase, Store, LABEL,
};

pub(super) const PREFIX: &str = "/__reader/ipc/";
static PICKER: Semaphore = Semaphore::const_new(1);
const NATIVE_MARKER: &str = "x-clasho-native-reader";
static NATIVE_VALUE: LazyLock<HeaderValue> = LazyLock::new(|| {
    HeaderValue::from_str(&Uuid::new_v4().to_string()).expect("UUID header value")
});

fn require_native(request: &InvokeHeaders<'_>) -> Result<(), FileError> {
    require_native_headers(request.headers())
}

/// Only the native responder stamps this marker; anything else is refused
/// before a session can be allocated or a byte read.
fn require_native_headers(headers: &HeaderMap) -> Result<(), FileError> {
    if headers.get(NATIVE_MARKER) == Some(&*NATIVE_VALUE) {
        Ok(())
    } else {
        Err(FileError::AccessDenied)
    }
}

pub(super) fn picker_is_open() -> bool {
    PICKER.available_permits() == 0
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Read {
    session_id: Uuid,
    offset: u64,
    length: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SessionId {
    session_id: Uuid,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Pick {
    kind: Option<PickKind>,
}

fn active(view: &Webview) -> Result<Arc<Files>, FileError> {
    if view.window().label() != LABEL || !view.url().is_ok_and(|url| page_url(&url)) {
        return Err(FileError::AccessDenied);
    }
    let store = view.app_handle().state::<Store>();
    let host = store.lock_recover();
    host.binding
        .as_ref()
        .filter(|b| b.phase == Phase::Mounted && b.label == view.label())
        .map(|b| Arc::clone(&b.files))
        .ok_or(FileError::AccessDenied)
}

fn begin(view: &Webview, session_id: Uuid) -> Result<Arc<Session>, FileError> {
    active(view)?.session(session_id)
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Failure {
    pub(super) code: FileError,
}

impl From<FileError> for Failure {
    fn from(code: FileError) -> Self {
        Self { code }
    }
}

pub(super) enum Body {
    Json(String),
    Read(ReadBlock),
}

pub(super) fn dispatch(
    view: &Webview,
    req: Request<Vec<u8>>,
    reply: impl FnOnce(Result<Body, FileError>) + Send + 'static,
) {
    let valid = req.method() == Method::POST && req.uri().query().is_none();
    let Some(origin) = trusted_origin(&req).filter(|_| valid) else {
        reply(Err(FileError::AccessDenied));
        return;
    };
    let Ok(generation) = active(view) else {
        reply(Err(FileError::AccessDenied));
        return;
    };
    let command = req.uri().path().strip_prefix(PREFIX).unwrap_or_default();
    let mut read = None;
    let mut identity = None;
    let payload = match command {
        "reader_pick" => serde_json::from_slice::<Pick>(req.body()).map(|args| serde_json::json!(args)),
        "reader_read" => serde_json::from_slice::<Read>(req.body()).map(|args| {
            read = Some(args);
            serde_json::json!({"sessionId": args.session_id, "offset": args.offset, "length": args.length})
        }),
        "reader_identity" | "reader_close" => serde_json::from_slice::<SessionId>(req.body()).map(|args| {
            if command == "reader_identity" {
                identity = Some(args.session_id);
            }
            serde_json::json!({"sessionId": args.session_id})
        }),
        _ => {
            reply(Err(FileError::AccessDenied));
            return;
        }
    };
    let Ok(body) = payload else {
        reply(Err(FileError::RangeInvalid));
        return;
    };
    // Supply only the runtime's observed source and label. Tauri resolves the
    // command ACL before calling any of the four registered command handlers.
    let mut headers = HeaderMap::new();
    headers.insert(NATIVE_MARKER, NATIVE_VALUE.clone());
    view.clone().on_message(
        InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: origin,
            body: InvokeBody::Json(body),
            headers,
            invoke_key: view.app_handle().invoke_key().into(),
        },
        Box::new(move |view, _, response, _, _| {
            spawn(async move {
                let result = match (response, read) {
                    (InvokeResponse::Ok(_), Some(args)) => {
                        match generation.session(args.session_id) {
                            Ok(session) => files::read(session, args.offset, args.length)
                                .await
                                .map(Body::Read),
                            Err(error) => Err(error),
                        }
                    }
                    (InvokeResponse::Ok(InvokeResponseBody::Json(json)), None) => {
                        Ok(Body::Json(json))
                    }
                    (InvokeResponse::Ok(InvokeResponseBody::Raw(_)), None) => {
                        Err(FileError::AccessDenied)
                    }
                    (InvokeResponse::Err(error), _) => {
                        Err(serde_json::from_value::<Failure>(error.0)
                            .map_or(FileError::AccessDenied, |failure| failure.code))
                    }
                };
                let app = view.app_handle().clone();
                post(&app, move |_| {
                    if !active(&view).is_ok_and(|current| Arc::ptr_eq(&current, &generation))
                        || (result.is_ok()
                            && identity.is_some_and(|id| {
                                !generation
                                    .session(id)
                                    .is_ok_and(|session| session.is_open())
                            }))
                    {
                        reply(Err(FileError::SessionClosed));
                    } else {
                        reply(result);
                    }
                });
            });
        }),
    );
}

async fn native_dialog(window: Window, kind: PickKind) -> Result<Option<PathBuf>, FileError> {
    let (tx, rx) = oneshot::channel();
    let (label, extensions) = kind.filter();
    window
        .app_handle()
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter(label, extensions)
        .pick_file(move |selection| {
            let _ = tx.send(selection);
        });
    rx.await
        .map_err(|_| FileError::FileUnreadable)?
        .map(|file| file.into_path().map_err(|_| FileError::SourceNotLocal))
        .transpose()
}

#[tauri::command]
pub(crate) async fn reader_pick(
    webview: Webview,
    request: InvokeHeaders<'_>,
    kind: Option<PickKind>,
) -> Result<Option<files::FileGrant>, Failure> {
    require_native(&request)?;
    let files = active(&webview)?;
    let kind = kind.unwrap_or_default();
    let path = {
        let _picker = PICKER.try_acquire().map_err(|_| FileError::Busy)?;
        files.check_capacity()?;
        native_dialog(webview.window(), kind).await?
    };
    accept_selection(files, path, kind).await
}

/// A cancelled picker yields no grant and opens nothing. Kept separate from the
/// dialog so the cancel branch is reachable without a window.
pub(super) async fn accept_selection(
    files: Arc<Files>,
    selection: Option<PathBuf>,
    kind: PickKind,
) -> Result<Option<files::FileGrant>, Failure> {
    let Some(path) = selection else {
        return Ok(None);
    };
    Ok(Some(
        spawn_blocking(move || files.open_as(&path, kind))
            .await
            .map_err(|_| FileError::FileUnreadable)??,
    ))
}

// Only the native responder can turn the approved request into a binary stream.
// A generic invoke cannot obtain bytes or cause a file read through this command.
#[tauri::command]
pub(crate) async fn reader_read(
    webview: Webview,
    request: InvokeHeaders<'_>,
    session_id: Uuid,
    offset: u64,
    length: u64,
) -> Result<(), Failure> {
    require_native(&request)?;
    Ok(begin(&webview, session_id)?.validate_range(offset, length)?)
}

#[tauri::command]
pub(crate) async fn reader_identity(
    webview: Webview,
    request: InvokeHeaders<'_>,
    session_id: Uuid,
) -> Result<files::Identity, Failure> {
    require_native(&request)?;
    let session = begin(&webview, session_id)?;
    Ok(files::identity(session, webview.app_handle().clone()).await?)
}

#[tauri::command]
pub(crate) async fn reader_close(
    webview: Webview,
    request: InvokeHeaders<'_>,
    session_id: Uuid,
) -> Result<files::Closed, Failure> {
    require_native(&request)?;
    Ok(active(&webview)?.close(session_id).await?)
}

#[derive(Serialize)]
struct DropReceipt {
    opened: Vec<files::FileGrant>,
    rejected: Vec<Failure>,
    overflow: usize,
}

pub(super) fn report_drop(view: Webview, paths: Vec<PathBuf>, overflow: usize) {
    let Ok(files) = active(&view) else {
        return;
    };
    let app = view.app_handle().clone();
    spawn(async move {
        let source = Arc::clone(&files);
        let Ok(result) = spawn_blocking(move || {
            let mut result = DropReceipt {
                opened: Vec::new(),
                rejected: Vec::new(),
                overflow,
            };
            for path in paths {
                match source.open(&path) {
                    Ok(grant) => result.opened.push(grant),
                    Err(error) => result.rejected.push(error.into()),
                }
            }
            result
        })
        .await
        else {
            return;
        };
        post(&app, move |_| {
            if active(&view).is_ok_and(|generation| Arc::ptr_eq(&files, &generation)) {
                let payload = serde_json::to_string(&result).expect("serializable file grants");
                if let Err(error) = view.eval(format!("window.dispatchEvent(new CustomEvent('reader-drop', {{ detail: {payload} }}));")) {
                    log::warn!("Cannot notify document reader of its file drop: {error}");
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_native_marker_header_is_admitted() {
        let mut admitted = HeaderMap::new();
        admitted.insert(NATIVE_MARKER, NATIVE_VALUE.clone());
        assert_eq!(require_native_headers(&admitted), Ok(()));

        assert_eq!(
            require_native_headers(&HeaderMap::new()).err(),
            Some(FileError::AccessDenied)
        );

        let mut forged = HeaderMap::new();
        forged.insert(NATIVE_MARKER, HeaderValue::from_static("forged-marker"));
        assert_eq!(
            require_native_headers(&forged).err(),
            Some(FileError::AccessDenied)
        );

        // A different header carrying a valid-looking value is not the marker.
        let mut misplaced = HeaderMap::new();
        misplaced.insert("x-other", NATIVE_VALUE.clone());
        assert_eq!(
            require_native_headers(&misplaced).err(),
            Some(FileError::AccessDenied)
        );
    }
}
