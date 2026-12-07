//! Focus crosses the WebView boundary only in response to a native accelerator.

use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    Arc,
};

use tauri::{Manager, Webview};
use uuid::Uuid;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, ExecuteScriptCompletedHandler, FocusChangedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Controller, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    },
};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::HWND,
        UI::{
            Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_F6, VK_LWIN, VK_MENU, VK_RWIN},
            WindowsAndMessaging::GetForegroundWindow,
        },
    },
};

use super::{current_focus_target, file_ipc, post, LABEL};

pub(super) fn install(
    view: &Webview,
    controller: &ICoreWebView2Controller,
    source_mount: Option<Uuid>,
) -> Result<()> {
    let app = view.app_handle().clone();
    let source_label = view.label().to_owned();
    let parent = view
        .window()
        .hwnd()
        .map_err(|_| windows::Win32::Foundation::E_HANDLE)?;
    let parent = parent.0 as usize;
    let focused = Arc::new(AtomicBool::new(false));
    let got = Arc::clone(&focused);
    let lost = Arc::clone(&focused);
    let mut token = 0;
    // These handlers are owned by this controller and never retain it.
    unsafe {
        controller.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                got.store(true, Relaxed);
                Ok(())
            })),
            &mut token,
        )?;
        controller.add_LostFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                lost.store(false, Relaxed);
                Ok(())
            })),
            &mut token,
        )?;
        controller.add_AcceleratorKeyPressed(&AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()); };
            let mut kind = Default::default();
            args.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN || !has_focus(&focused, parent) {
                return Ok(());
            }
            let mut key = 0;
            args.VirtualKey(&mut key)?;
            if key != u32::from(VK_F6.0)
                || [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].iter().any(|key| GetKeyState(i32::from(key.0)) < 0)
            {
                return Ok(());
            }
            let Some((id, target)) = current_focus_target(&app, source_mount) else { return Ok(()); };
            args.SetHandled(true)?;
            let mut physical = Default::default();
            args.PhysicalKeyStatus(&mut physical)?;
            if physical.WasKeyDown.as_bool() { return Ok(()); }

            // The accelerator callback synchronously blocks the browser process.
            // Leave it before inspecting modal state or calling either controller.
            let source = source_label.clone();
            let focused = Arc::clone(&focused);
            post(&app, move |app| {
                if !has_focus(&focused, parent) || !still_current(app, source_mount, id, &target) { return; }
                let Some(view) = app.get_webview(&source) else { return; };
                let handle = app.clone();
                let _ = view.with_webview(move |native| {
                    let Ok(core) = native.controller().CoreWebView2() else { return; };
                    let _ = core.ExecuteScript(
                        w!(r#"document.hasFocus() && !document.querySelector('dialog[open], [role="dialog"][aria-modal="true"], [role="alertdialog"][aria-modal="true"]')"#),
                        &ExecuteScriptCompletedHandler::create(Box::new(move |status, value| {
                            if status.is_ok() && value == "true" {
                                post(&handle, move |app| {
                                    if !has_focus(&focused, parent) || !still_current(app, source_mount, id, &target) { return; }
                                    let Some(view) = app.get_webview(&target) else { return; };
                                    if let Err(error) = view.set_focus().and_then(|()| {
                                        if target == LABEL {
                                            view.eval(r#"document.querySelector('[data-workbench-section="documents"][aria-current="page"]')?.focus()"#)
                                        } else {
                                            view.eval("window.dispatchEvent(new Event('clasho-reader-focus'))")
                                        }
                                    }) {
                                        log::warn!("Could not transfer document focus: {error}");
                                    }
                                });
                            }
                            Ok(())
                        })),
                    );
                });
            });
            Ok(())
        })), &mut token)
    }
}

fn has_focus(focused: &AtomicBool, parent: usize) -> bool {
    focused.load(Relaxed)
        && !file_ipc::picker_is_open()
        && unsafe { GetForegroundWindow() } == HWND(parent as *mut _)
}

fn still_current(app: &tauri::AppHandle, source: Option<Uuid>, id: Uuid, target: &str) -> bool {
    current_focus_target(app, source)
        .is_some_and(|(current_id, label)| current_id == id && label == target)
}
