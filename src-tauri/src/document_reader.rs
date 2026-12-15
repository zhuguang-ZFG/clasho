//! Same-window Windows reader: isolated assets and generation-bound file access.

use std::{
    borrow::Cow,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tauri::{
    http::{Method, Request, Response, StatusCode},
    webview::{NewWindowResponse, PageLoadEvent, PageLoadPayload},
    AppHandle, Emitter, EventTarget, Manager, PhysicalPosition, PhysicalSize, Rect, RunEvent, Url,
    Webview, WebviewBuilder, WebviewUrl, Window, WindowEvent, Wry,
};
use tokio::sync::oneshot;

use crate::{main_window::LABEL, sync_utils::MutexExt};

mod drop_target;
pub(crate) mod file_ipc;
mod files;
mod focus;
mod stream;
#[cfg(test)]
mod tests;
mod transport;
mod webview2;

const ORIGIN: &str = "https://clasho-reader.localhost";
const ENTRY: &str = "https://clasho-reader.localhost/index.html";
const READY_PATH: &str = "/__reader/ready";
const FAILED_PATH: &str = "/__reader/failed";
const CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; worker-src 'self'; connect-src 'self'; img-src 'self' data: blob:; font-src 'self' blob: data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const WORKER_CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src https://clasho-reader.localhost/pdf-resources/";
pub(crate) const BUNDLED: bool = cfg!(feature = "bundled-reader");
#[cfg(feature = "bundled-reader")]
const ASSETS: &[(&str, &str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/reader_assets.rs"));
#[cfg(not(feature = "bundled-reader"))]
const ASSETS: &[(&str, &str, &[u8])] = &[];

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ReaderArea {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    layout_revision: u64,
    geometry_epoch: u64,
}

impl ReaderArea {
    fn bounds(self, window: &Window) -> Result<Option<Rect>, Reason> {
        if [self.x, self.y, self.width, self.height]
            .iter()
            .any(|n| !n.is_finite() || *n < 0.0)
        {
            return Err(Reason::LayoutInvalid);
        }
        if self.width == 0.0 || self.height == 0.0 {
            return Ok(None);
        }
        let size = window.inner_size().map_err(|_| Reason::OriginUnavailable)?;
        let scale = window
            .scale_factor()
            .map_err(|_| Reason::OriginUnavailable)?;
        self.physical_bounds(size, scale)
    }

    fn physical_bounds(self, size: PhysicalSize<u32>, scale: f64) -> Result<Option<Rect>, Reason> {
        let [left, top, right, bottom] =
            [self.x, self.y, self.x + self.width, self.y + self.height]
                .map(|n| (n * scale).round());
        let max_x = f64::from(size.width.min(i32::MAX as u32));
        let max_y = f64::from(size.height.min(i32::MAX as u32));
        // Chromium's integer CSS viewport and the physical client bounds
        // can round in opposite directions at fractional Windows scale.
        if !right.is_finite() || !bottom.is_finite() || right > max_x + 1.0 || bottom > max_y + 1.0
        {
            return Err(Reason::LayoutInvalid);
        }
        let (left, right) = (left.min(max_x), right.min(max_x));
        let (top, bottom) = (top.min(max_y), bottom.min(max_y));
        if left == right || top == bottom {
            return Ok(None);
        }
        Ok(Some(Rect {
            position: PhysicalPosition::new(left as i32, top as i32).into(),
            size: PhysicalSize::new((right - left) as u32, (bottom - top) as u32).into(),
        }))
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Reason {
    CapabilityMissing,
    OriginUnavailable,
    AclRejected,
    LayoutInvalid,
    WebviewCrashed,
    BuildMismatch,
}

impl Reason {
    fn explanation(self) -> &'static str {
        match self {
            Self::CapabilityMissing => "This build does not include the document reader.",
            Self::OriginUnavailable => "The isolated preview could not be opened.",
            Self::AclRejected => "The current view is not allowed to control the document preview.",
            Self::LayoutInvalid => "The preview layout is no longer current.",
            Self::WebviewCrashed => "The document preview stopped responding.",
            Self::BuildMismatch => {
                "The document preview could not be released or a preview is already open."
            }
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Failure {
    reason: Reason,
    explanation: &'static str,
    geometry_epoch: u64,
}

impl Failure {
    fn new(app: &AppHandle, reason: Reason) -> Self {
        Self {
            reason,
            explanation: reason.explanation(),
            geometry_epoch: epoch(app),
        }
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MountReceipt {
    mount_id: uuid::Uuid,
    generation: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReleaseReason {
    Navigate,
    Reload,
    Lightweight,
    Exit,
}

#[derive(Serialize)]
pub(crate) struct ReleaseReceipt {
    released: bool,
}

#[derive(Clone, Copy, Serialize)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum MountState {
    Idle,
    Mounting {
        mount_id: uuid::Uuid,
    },
    Mounted {
        mount_id: uuid::Uuid,
        generation: u64,
        origin: &'static str,
    },
    Unmounting {
        mount_id: uuid::Uuid,
    },
    Released {
        mount_id: uuid::Uuid,
        released_at: chrono::DateTime<chrono::Utc>,
    },
    Failed {
        mount_id: Option<uuid::Uuid>,
        reason: Reason,
        explanation: &'static str,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Creating,
    Loading,
    AwaitingReady,
    Ready,
    Mounted,
    Destroying,
}

struct Binding {
    receipt: MountReceipt,
    label: String,
    phase: Phase,
    creating: bool,
    waiting_for_files: bool,
    failure: Option<Reason>,
    revision: u64,
    bounds: Option<Rect>,
    files: Arc<files::Files>,
    completion: Option<oneshot::Sender<Result<MountReceipt, Failure>>>,
}

impl Binding {
    fn status(&self) -> MountState {
        let MountReceipt {
            mount_id,
            generation,
        } = self.receipt;
        match self.phase {
            Phase::Creating | Phase::Loading | Phase::AwaitingReady | Phase::Ready => {
                MountState::Mounting { mount_id }
            }
            Phase::Mounted => MountState::Mounted {
                mount_id,
                generation,
                origin: ORIGIN,
            },
            Phase::Destroying => MountState::Unmounting { mount_id },
        }
    }
}

struct Host {
    geometry_epoch: u64,
    sequence: u64,
    generation: u64,
    binding: Option<Binding>,
}

impl Default for Host {
    fn default() -> Self {
        Self {
            geometry_epoch: 1,
            sequence: 0,
            generation: 0,
            binding: None,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Notice {
    sequence: u64,
    geometry_epoch: u64,
    state: MountState,
}

type Store = Mutex<Host>;

pub(crate) fn epoch(app: &AppHandle) -> u64 {
    app.state::<Store>().lock_recover().geometry_epoch
}

pub(crate) fn init() -> tauri::plugin::TauriPlugin<Wry> {
    tauri::plugin::Builder::<_, ()>::new("document-preview")
        .setup(|app, _| {
            app.manage(Store::default());
            app.manage(files::Key::new(&app.config().identifier));
            Ok(())
        })
        .on_webview_ready(|view| {
            if matches!(view.label(), LABEL | crate::tray_panel::PANEL_LABEL) {
                webview2::configure_host_view(&view);
            }
        })
        .on_event(|app, event| {
            if matches!(event, RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } if label == LABEL) {
                handle_window_destroyed(&app.state::<Store>());
            }
        })
        .build()
}

/// The reader window is gone: every session it owned is revoked, and the
/// binding is cleared so nothing can address it again. Kept separate from the
/// Tauri event so the teardown path is reachable without a window.
fn handle_window_destroyed(store: &Store) -> Option<Binding> {
    let binding = {
        let mut host = store.lock_recover();
        host.geometry_epoch += 1;
        host.binding.take()
    };
    if let Some(binding) = &binding {
        binding.files.revoke();
        transport::cancel(binding.receipt.mount_id);
        drop_target::revoke(binding.receipt.mount_id);
    }
    binding
}

fn publish(app: &AppHandle, terminal: Option<MountState>) {
    let notice = {
        let store = app.state::<Store>();
        let mut host = store.lock_recover();
        host.sequence += 1;
        Notice {
            sequence: host.sequence,
            geometry_epoch: host.geometry_epoch,
            state: terminal.unwrap_or_else(|| {
                host.binding
                    .as_ref()
                    .map_or(MountState::Idle, Binding::status)
            }),
        }
    };
    if let Err(error) = app.emit_to(EventTarget::webview(LABEL), "reader-mount-state", notice) {
        log::warn!("Cannot publish document preview state: {error}");
    }
}

fn page_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("clasho-reader.localhost")
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/index.html"
        && url.query().is_none()
}

fn asset_response(request: &Request<Vec<u8>>, allowed: bool) -> Response<Cow<'static, [u8]>> {
    let uri = request.uri();
    let (status, mime, asset) = if !allowed || !transport::reader_uri(uri) {
        (
            StatusCode::FORBIDDEN,
            "text/plain; charset=utf-8",
            &b"Forbidden"[..],
        )
    } else if !matches!(*request.method(), Method::GET | Method::HEAD) {
        (
            StatusCode::METHOD_NOT_ALLOWED,
            "text/plain; charset=utf-8",
            &b"Method not allowed"[..],
        )
    } else if uri.query().is_none() {
        match ASSETS.binary_search_by_key(&uri.path(), |asset| asset.0) {
            Ok(i) => (StatusCode::OK, ASSETS[i].1, ASSETS[i].2),
            Err(_) => (
                StatusCode::NOT_FOUND,
                "text/plain; charset=utf-8",
                &b"Not found"[..],
            ),
        }
    } else {
        (
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            &b"Not found"[..],
        )
    };
    let mut response = Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Content-Length", asset.len())
        .header(
            "Content-Security-Policy",
            if uri.path().starts_with("/assets/pdf.worker.min-") && uri.path().ends_with(".mjs") {
                WORKER_CSP
            } else {
                CSP
            },
        )
        .header("Cache-Control", "no-store")
        .header("Cross-Origin-Resource-Policy", "same-origin")
        .header("Referrer-Policy", "no-referrer")
        .header("X-Content-Type-Options", "nosniff");
    if status == StatusCode::METHOD_NOT_ALLOWED {
        response = response.header("Allow", "GET, HEAD");
    }
    let body: &[u8] = if request.method() == Method::HEAD {
        &[]
    } else {
        asset
    };
    response
        .body(Cow::Borrowed(body))
        .expect("constant document preview response headers")
}

fn arm_ready(app: &AppHandle, id: uuid::Uuid) -> bool {
    let store = app.state::<Store>();
    let mut host = store.lock_recover();
    let Some(binding) = host
        .binding
        .as_mut()
        .filter(|b| b.receipt.mount_id == id && b.phase == Phase::Loading)
    else {
        return false;
    };
    binding.phase = Phase::AwaitingReady;
    true
}

fn trusted_origin(req: &Request<Vec<u8>>) -> Option<Url> {
    // Use the browser-supplied transport header, not script options or generic `Local`.
    let mut origins = req.headers().get_all(tauri::http::header::ORIGIN).iter();
    let origin = origins.next()?.to_str().ok()?;
    if origins.next().is_some() || (origin != ORIGIN && origin.strip_suffix(":443") != Some(ORIGIN))
    {
        return None;
    }
    Url::parse(origin).ok()
}

fn claim_ready(app: &AppHandle, label: &str, req: &Request<Vec<u8>>, rendered: bool) -> bool {
    let uri = req.uri();
    if req.method() != Method::POST
        || !transport::reader_uri(uri)
        || uri.query().is_some()
        || !req.body().is_empty()
    {
        return false;
    }

    if trusted_origin(req).is_none() {
        return false;
    }

    let store = app.state::<Store>();
    let id = store
        .lock_recover()
        .binding
        .as_ref()
        .filter(|b| b.label == label && b.phase == Phase::AwaitingReady)
        .map(|b| b.receipt.mount_id);
    let Some(id) = id else {
        return false;
    };
    if !app.get_webview(label).is_some_and(|view| {
        view.window().label() == LABEL && view.url().is_ok_and(|url| page_url(&url))
    }) {
        return false;
    }
    {
        let mut host = store.lock_recover();
        let Some(binding) = host
            .binding
            .as_mut()
            .filter(|b| b.receipt.mount_id == id && b.phase == Phase::AwaitingReady)
        else {
            return false;
        };
        binding.phase = if rendered {
            Phase::Ready
        } else {
            Phase::Destroying
        };
    }
    post(app, move |app| {
        if rendered {
            mounted(app, id);
        } else {
            log::warn!("Bundled document reader failed to start");
            release(app, id, Some(Reason::OriginUnavailable));
        }
    });
    true
}

fn serve(view: &Webview, req: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let app = view.app_handle();
    let label = view.label();
    if matches!(req.uri().path(), READY_PATH | FAILED_PATH) {
        let ready = req.uri().path() == READY_PATH;
        let status = if claim_ready(app, label, req, ready) {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::FORBIDDEN
        };
        return Response::builder()
            .status(status)
            .header("Cache-Control", "no-store")
            .body(Cow::Borrowed(&[][..]))
            .expect("constant reader handshake headers");
    }
    let store = app.state::<Store>();
    let allowed = store
        .lock_recover()
        .binding
        .as_ref()
        .is_some_and(|binding| {
            binding.label == label
                && matches!(
                    binding.phase,
                    Phase::Loading | Phase::AwaitingReady | Phase::Ready | Phase::Mounted
                )
        });
    asset_response(req, allowed)
}

fn main_sender(view: &Webview) -> Result<Window, Failure> {
    let app = view.app_handle();
    let window = view.window();
    let allowed = view.label() == LABEL
        && window.label() == LABEL
        && view.url().is_ok_and(|url| {
            if !url.username().is_empty() || url.password().is_some() {
                return false;
            }
            (matches!(url.scheme(), "http" | "https")
                && url.host_str() == Some("tauri.localhost")
                && url.port().is_none())
                || (tauri::is_dev()
                    && app
                        .config()
                        .build
                        .dev_url
                        .as_ref()
                        .is_some_and(|dev| dev.origin() == url.origin()))
        });
    if allowed {
        Ok(window)
    } else {
        Err(Failure::new(app, Reason::AclRejected))
    }
}

async fn on_ui<T: Send + 'static>(
    app: &AppHandle,
    action: impl FnOnce(&AppHandle) -> T + Send + 'static,
) -> Result<T, Failure> {
    let (tx, rx) = oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(action(&handle));
    })
    .map_err(|_| Failure::new(app, Reason::OriginUnavailable))?;
    rx.await
        .map_err(|_| Failure::new(app, Reason::OriginUnavailable))
}

// COM event callbacks must return before another operation starts or destroys their controller.
fn post(app: &AppHandle, action: impl FnOnce(&AppHandle) + Send + 'static) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let handle = app.clone();
        if let Err(error) = app.run_on_main_thread(move || action(&handle)) {
            log::warn!("Cannot schedule document preview update: {error}");
        }
    });
}

fn release(app: &AppHandle, id: uuid::Uuid, failure: Option<Reason>) -> bool {
    let (label, pending, creating, files, failure) = {
        let store = app.state::<Store>();
        let mut host = store.lock_recover();
        let Some(binding) = host.binding.as_mut().filter(|b| b.receipt.mount_id == id) else {
            return true;
        };
        binding.phase = Phase::Destroying;
        binding.failure = binding.failure.or(failure);
        (
            binding.label.clone(),
            binding.completion.take(),
            binding.creating,
            Arc::clone(&binding.files),
            binding.failure,
        )
    };
    files.revoke();
    publish(app, None);
    if let Some(pending) = pending {
        let _ = pending.send(Err(Failure::new(
            app,
            failure.unwrap_or(Reason::OriginUnavailable),
        )));
    }
    if creating {
        return false;
    }
    transport::cancel(id);
    drop_target::revoke(id);
    if let Some(view) = app.get_webview(&label) {
        if let Err(error) = view.close() {
            log::warn!("Cannot close document preview: {error}");
            return false;
        }
    }
    if !files.drained() {
        let store = app.state::<Store>();
        let mut host = store.lock_recover();
        let Some(binding) = host.binding.as_mut().filter(|b| b.receipt.mount_id == id) else {
            return true;
        };
        if !std::mem::replace(&mut binding.waiting_for_files, true) {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                files.wait_drained().await;
                post(&app, move |app| {
                    release(app, id, None);
                });
            });
        }
        return false;
    }
    {
        let store = app.state::<Store>();
        let mut host = store.lock_recover();
        if host
            .binding
            .as_ref()
            .is_some_and(|b| b.receipt.mount_id == id)
        {
            host.binding = None;
        }
    }
    let terminal = match failure {
        Some(reason) => MountState::Failed {
            mount_id: Some(id),
            reason,
            explanation: reason.explanation(),
        },
        None => MountState::Released {
            mount_id: id,
            released_at: chrono::Utc::now(),
        },
    };
    publish(app, Some(terminal));
    true
}

fn current_id(app: &AppHandle) -> Option<uuid::Uuid> {
    app.state::<Store>()
        .lock_recover()
        .binding
        .as_ref()
        .map(|b| b.receipt.mount_id)
}

fn revoke_current(app: &AppHandle) -> Option<uuid::Uuid> {
    revoke_binding(&app.state::<Store>())
}

/// Unmount path: mark the binding as being torn down, then revoke every
/// session it owns before anything else runs.
fn revoke_binding(store: &Store) -> Option<uuid::Uuid> {
    let (id, files) = {
        let mut host = store.lock_recover();
        let binding = host.binding.as_mut()?;
        binding.phase = Phase::Destroying;
        (binding.receipt.mount_id, Arc::clone(&binding.files))
    };
    files.revoke();
    Some(id)
}

pub(crate) fn release_for_window(app: &AppHandle) {
    if let Some(id) = revoke_current(app) {
        let handle = app.clone();
        if let Err(error) = app.run_on_main_thread(move || {
            release(&handle, id, None);
        }) {
            log::warn!("Cannot schedule document preview teardown: {error}");
        }
    }
}

pub(crate) fn main_page_load(view: &Webview, payload: &PageLoadPayload<'_>) {
    if view.label() == LABEL && payload.event() == PageLoadEvent::Started {
        if let Some(id) = revoke_current(view.app_handle()) {
            post(view.app_handle(), move |app| {
                release(app, id, None);
            });
        }
    }
}

pub(crate) fn window_event(window: &Window, event: &WindowEvent) {
    if !matches!(
        event,
        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
    ) {
        return;
    }
    let app = window.app_handle();
    let active = {
        let store = app.state::<Store>();
        let mut host = store.lock_recover();
        host.geometry_epoch += 1;
        host.binding.as_mut().and_then(|b| {
            b.bounds = None;
            (b.phase == Phase::Mounted).then(|| (b.label.clone(), b.receipt.mount_id))
        })
    };
    if let Some((label, id)) = active {
        if let Some(view) = app.get_webview(&label) {
            if let Err(error) = view.hide() {
                log::warn!("Cannot hide document preview during a geometry change: {error}");
                post(app, move |app| {
                    release(app, id, Some(Reason::WebviewCrashed));
                });
            }
        }
    }
    publish(app, None);
}

fn present(view: &Webview, bounds: Option<Rect>, focus: bool) -> tauri::Result<()> {
    let Some(bounds) = bounds else {
        return view.hide();
    };
    view.set_bounds(bounds)?;
    view.show()?;
    if focus {
        view.set_focus()?;
    }
    Ok(())
}

fn current_focus_target(
    app: &AppHandle,
    source: Option<uuid::Uuid>,
) -> Option<(uuid::Uuid, String)> {
    let store = app.state::<Store>();
    let host = store.lock_recover();
    let binding = host.binding.as_ref()?;
    if binding.phase != Phase::Mounted || binding.bounds.is_none() {
        return None;
    }
    let id = binding.receipt.mount_id;
    match source {
        None => Some((id, binding.label.clone())),
        Some(source) if source == id => Some((id, LABEL.into())),
        Some(_) => None,
    }
}

fn mounted(app: &AppHandle, id: uuid::Uuid) {
    let (label, bounds) = {
        let store = app.state::<Store>();
        let host = store.lock_recover();
        let Some(b) = host
            .binding
            .as_ref()
            .filter(|b| b.receipt.mount_id == id && b.phase == Phase::Ready)
        else {
            return;
        };
        (b.label.clone(), b.bounds)
    };
    let ready = app.get_webview(&label).is_some_and(|view| {
        view.url().is_ok_and(|url| page_url(&url)) && present(&view, bounds, true).is_ok()
    });
    if !ready {
        release(app, id, Some(Reason::OriginUnavailable));
        return;
    }
    let completion = {
        let store = app.state::<Store>();
        let mut host = store.lock_recover();
        let Some(b) = host
            .binding
            .as_mut()
            .filter(|b| b.receipt.mount_id == id && b.phase == Phase::Ready)
        else {
            return;
        };
        b.phase = Phase::Mounted;
        b.completion.take().map(|tx| (tx, b.receipt))
    };
    if bounds.is_some() {
        if let Some(view) = app.get_webview(&label) {
            let _ = view.eval("window.dispatchEvent(new Event('clasho-reader-focus'))");
        }
    }
    publish(app, None);
    if let Some((tx, receipt)) = completion {
        let _ = tx.send(Ok(receipt));
    }
}

fn start(
    view: &Webview,
    area: ReaderArea,
) -> Result<(uuid::Uuid, oneshot::Receiver<Result<MountReceipt, Failure>>), Failure> {
    let app = view.app_handle();
    let window = main_sender(view)?;
    if !BUNDLED {
        return Err(Failure::new(app, Reason::CapabilityMissing));
    }
    let data_directory = app
        .path()
        .app_local_data_dir()
        .map_err(|_| Failure::new(app, Reason::OriginUnavailable))?
        .join("reader-webview");
    let bounds = area
        .bounds(&window)
        .map_err(|reason| Failure::new(app, reason))?;
    let (tx, rx) = oneshot::channel();
    let id = uuid::Uuid::new_v4();
    let label = {
        let store = app.state::<Store>();
        let mut host = store.lock_recover();
        // No Tauri calls while holding the binding: WebView2 creation can pump native messages.
        let invalid = if host.geometry_epoch != area.geometry_epoch {
            Some(Reason::LayoutInvalid)
        } else if host.binding.is_some() {
            Some(Reason::BuildMismatch)
        } else {
            None
        };
        if let Some(reason) = invalid {
            return Err(Failure {
                reason,
                explanation: reason.explanation(),
                geometry_epoch: host.geometry_epoch,
            });
        }
        host.generation += 1;
        let generation = host.generation;
        let label = format!("document-reader-{generation}");
        host.binding = Some(Binding {
            receipt: MountReceipt {
                mount_id: id,
                generation,
            },
            label: label.clone(),
            phase: Phase::Creating,
            creating: true,
            waiting_for_files: false,
            failure: None,
            revision: area.layout_revision,
            bounds,
            files: Arc::new(files::Files::default()),
            completion: Some(tx),
        });
        label
    };
    publish(app, None);
    let blank = Url::parse("about:blank").expect("constant blank URL");
    let navigation = app.clone();
    let creating = window.add_child(
        WebviewBuilder::new(&label, WebviewUrl::External(blank))
            .use_https_scheme(true)
            .data_directory(data_directory)
            .focused(false)
            .devtools(false)
            .disable_drag_drop_handler()
            .on_navigation(move |url| {
                let store = navigation.state::<Store>();
                let host = store.lock_recover();
                host.binding.as_ref().is_some_and(|binding| {
                    binding.receipt.mount_id == id
                        && match binding.phase {
                            Phase::Creating => url.as_str() == "about:blank",
                            Phase::Loading => page_url(url) && url.fragment().is_none(),
                            _ => false,
                        }
                })
            })
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .on_download(|_, _| false),
        PhysicalPosition::new(0, 0),
        PhysicalSize::new(1, 1),
    );
    let load = {
        let store = app.state::<Store>();
        let mut host = store.lock_recover();
        if let Some(b) = host.binding.as_mut().filter(|b| b.receipt.mount_id == id) {
            b.creating = false;
            if b.phase == Phase::Creating {
                b.phase = Phase::Loading;
                true
            } else {
                false
            }
        } else {
            false
        }
    };
    match creating {
        Ok(child) if load => {
            if let Err(error) = child
                .hide()
                .map_err(|error| error.to_string())
                .and_then(|()| webview2::install(&child, id))
            {
                log::warn!("Cannot initialize document preview: {error}");
                release(app, id, Some(Reason::OriginUnavailable));
            }
        }
        Ok(child) => {
            if current_id(app) == Some(id) {
                release(app, id, None);
            } else if let Err(error) = child.close() {
                log::warn!("Cannot discard old document preview: {error}");
            }
        }
        Err(error) => {
            log::warn!("Cannot create document preview WebView: {error}");
            release(app, id, Some(Reason::OriginUnavailable));
        }
    }
    Ok((id, rx))
}

#[tauri::command]
pub(crate) async fn reader_mount(
    webview: Webview,
    area: ReaderArea,
) -> Result<MountReceipt, Failure> {
    let app = webview.app_handle().clone();
    let (id, done) = on_ui(&app, move |_| start(&webview, area)).await??;
    match tokio::time::timeout(Duration::from_secs(8), done).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(Failure::new(&app, Reason::OriginUnavailable)),
        Err(_) => {
            on_ui(&app, move |app| {
                release(app, id, Some(Reason::OriginUnavailable))
            })
            .await?;
            Err(Failure::new(&app, Reason::OriginUnavailable))
        }
    }
}

#[tauri::command]
pub(crate) async fn reader_layout(
    webview: Webview,
    mount_id: uuid::Uuid,
    area: ReaderArea,
) -> Result<(), Failure> {
    let app = webview.app_handle().clone();
    on_ui(&app, move |app| {
        let window = main_sender(&webview)?;
        let bounds = area
            .bounds(&window)
            .map_err(|reason| Failure::new(app, reason))?;
        let target = {
            let store = app.state::<Store>();
            let mut host = store.lock_recover();
            let epoch = host.geometry_epoch;
            let Some(binding) = host.binding.as_mut().filter(|b| {
                b.receipt.mount_id == mount_id
                    && b.phase != Phase::Destroying
                    && area.geometry_epoch == epoch
                    && area.layout_revision > b.revision
            }) else {
                let reason = Reason::LayoutInvalid;
                return Err(Failure {
                    reason,
                    geometry_epoch: epoch,
                    explanation: reason.explanation(),
                });
            };
            binding.revision = area.layout_revision;
            binding.bounds = bounds;
            (binding.phase == Phase::Mounted).then(|| binding.label.clone())
        };
        if let Some(label) = target {
            let applied = app
                .get_webview(&label)
                .is_some_and(|view| present(&view, bounds, false).is_ok());
            if !applied {
                release(app, mount_id, Some(Reason::WebviewCrashed));
                return Err(Failure::new(app, Reason::WebviewCrashed));
            }
        }
        Ok(())
    })
    .await?
}

#[tauri::command]
pub(crate) async fn reader_unmount(
    webview: Webview,
    mount_id: uuid::Uuid,
    reason: ReleaseReason,
) -> Result<ReleaseReceipt, Failure> {
    let app = webview.app_handle().clone();
    on_ui(&app, move |app| {
        main_sender(&webview)?;
        let was_current = current_id(app) == Some(mount_id);
        let released = release(app, mount_id, None);
        if was_current && released && matches!(reason, ReleaseReason::Navigate) {
            let _ = webview.set_focus();
        }
        Ok(ReleaseReceipt { released })
    })
    .await?
}
