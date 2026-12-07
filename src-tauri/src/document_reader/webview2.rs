use std::sync::mpsc;

use tauri::{Manager, Url, Webview};
use webview2_com::{
    take_pwstr, ExecuteScriptCompletedHandler, LaunchingExternalUriSchemeEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Controller4, ICoreWebView2NavigationCompletedEventArgs2,
        ICoreWebView2Settings3, ICoreWebView2Settings4, ICoreWebView2_18,
        COREWEBVIEW2_PERMISSION_STATE_DENY,
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
        COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED,
    },
    NavigationCompletedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
};
use windows::core::{Interface, BOOL, PWSTR};

use super::{
    arm_ready, drop_target, focus, page_url, post, release, transport, Reason, ENTRY, FAILED_PATH,
};

pub(super) fn configure_host_view(view: &Webview) {
    let view_handle = view.clone();
    if let Err(error) = view.with_webview(move |native| {
        let controller = native.controller();
        // No Wry drop handler is installed for either host view. Explicitly turn
        // off the browser's default external drop behavior as well.
        if let Err(error) = controller
            .cast::<ICoreWebView2Controller4>()
            .and_then(|controller| unsafe { controller.SetAllowExternalDrop(false) })
        {
            log::warn!("Cannot disable external WebView drops: {error}");
        }
        if view_handle.label() == super::LABEL {
            if let Err(error) = focus::install(&view_handle, &controller, None) {
                log::warn!("Cannot install main WebView keyboard handoff: {error}");
            }
        }
    }) {
        log::warn!("Cannot configure host WebView: {error}");
    }
}

/// Called on the window thread while the child is hidden and still blank.
pub(super) fn install(view: &Webview, id: uuid::Uuid) -> Result<(), String> {
    let app = view.app_handle().clone();
    let drop_view = view.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    view.with_webview(move |native| {
        let initialize = || -> windows::core::Result<()> {
            // SAFETY: All COM objects here belong to the WebView controller on this thread.
            // Event arguments and the strings returned by COM are consumed in their callbacks.
            unsafe {
                let controller = native.controller();
                controller
                    .cast::<ICoreWebView2Controller4>()?
                    .SetAllowExternalDrop(false)?;
                let mut parent = windows::Win32::Foundation::HWND::default();
                controller.ParentWindow(&mut parent)?;
                // The controller must be hosted in its own child, not the top-level HWND.
                let top = drop_view.window().hwnd().map_err(|_| windows::Win32::Foundation::E_HANDLE)?;
                if parent == top || !windows::Win32::UI::WindowsAndMessaging::IsChild(top, parent).as_bool() {
                    return Err(windows::Win32::Foundation::E_HANDLE.into());
                }
                drop_target::register(&drop_view, id, parent)?;
                focus::install(&drop_view, &controller, Some(id))?;
                let core = controller.CoreWebView2()?;
                let settings = core.Settings()?;
                settings.SetAreDevToolsEnabled(false)?;
                settings.SetAreDefaultContextMenusEnabled(false)?;
                settings.SetAreDefaultScriptDialogsEnabled(false)?;
                settings.SetIsBuiltInErrorPageEnabled(false)?;
                settings.SetAreHostObjectsAllowed(false)?;
                let autofill = settings.cast::<ICoreWebView2Settings4>()?;
                autofill.SetIsPasswordAutosaveEnabled(false)?;
                autofill.SetIsGeneralAutofillEnabled(false)?;
                settings.SetIsScriptEnabled(true)?;
                settings.SetIsWebMessageEnabled(false)?;
                settings
                    .cast::<ICoreWebView2Settings3>()?
                    .SetAreBrowserAcceleratorKeysEnabled(false)?;

                transport::install(drop_view.clone(), id, &core, native.environment())?;
                let mut token = 0;
                core.cast::<ICoreWebView2_18>()?.add_LaunchingExternalUriScheme(
                    &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
                        if let Some(args) = args {
                            args.SetCancel(true)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
                core.add_PermissionRequested(
                    &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                        if let Some(args) = args {
                            args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;

                let on_complete = app.clone();
                let ready_script: Vec<u16> = format!(r#"
                    void (async () => {{
                        try {{ await globalThis.clashoReaderStart(); }}
                        catch {{
                            await fetch('{FAILED_PATH}', {{ method: 'POST', mode: 'same-origin', credentials: 'omit', redirect: 'error', referrerPolicy: 'same-origin' }});
                        }}
                    }})().catch(() => {{}});
                "#).encode_utf16().chain(Some(0)).collect();
                core.add_NavigationCompleted(
                    &NavigationCompletedEventHandler::create(Box::new(move |core, args| {
                        let (Some(core), Some(args)) = (core, args) else {
                            return Ok(());
                        };
                        let mut source = PWSTR::null();
                        core.Source(&mut source)?;
                        let source = take_pwstr(source);
                        if source == "about:blank" {
                            return Ok(());
                        }
                        let mut success = BOOL::default();
                        args.IsSuccess(&mut success)?;
                        if !success.as_bool() {
                            let mut status = Default::default();
                            args.WebErrorStatus(&mut status)?;
                            if status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                                return Ok(());
                            }
                        }
                        let mut status_code = 0;
                        args.cast::<ICoreWebView2NavigationCompletedEventArgs2>()?
                            .HttpStatusCode(&mut status_code)?;
                        let ready = success.as_bool()
                            && status_code == 200
                            && Url::parse(&source).is_ok_and(|url| page_url(&url));
                        if ready {
                            if arm_ready(&on_complete, id) {
                                // The host starts the pinned renderer after successful navigation.
                                core.ExecuteScript(
                                    windows::core::PCWSTR(ready_script.as_ptr()),
                                    &ExecuteScriptCompletedHandler::create(Box::new(|status, _| status)),
                                )?;
                            }
                        } else {
                            post(&on_complete, move |app| {
                                release(app, id, Some(Reason::OriginUnavailable));
                            });
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
                let on_failure = app.clone();
                core.add_ProcessFailed(
                    &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut kind = Default::default();
                        args.ProcessFailedKind(&mut kind)?;
                        if matches!(
                            kind,
                            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                                | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                                | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE
                        ) {
                            post(&on_failure, move |app| {
                                release(app, id, Some(Reason::WebviewCrashed));
                            });
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;

                let target: Vec<u16> = ENTRY.encode_utf16().chain(Some(0)).collect();
                core.Navigate(windows::core::PCWSTR(target.as_ptr()))
            }
        };
        let _ = tx.send(initialize());
    })
    .map_err(|error| error.to_string())?;
    // On the window thread Wry runs the handler inline; no callback means no controller.
    rx.try_recv()
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}
