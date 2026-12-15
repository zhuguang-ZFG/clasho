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
            let mut key = 0;
            args.VirtualKey(&mut key)?;
            let modifiers = (
                GetKeyState(i32::from(VK_CONTROL.0)) < 0,
                GetKeyState(i32::from(VK_MENU.0)) < 0,
                GetKeyState(i32::from(VK_LWIN.0)) < 0,
                GetKeyState(i32::from(VK_RWIN.0)) < 0,
            );
            let accepted = is_unmodified_f6_keydown(
                kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
                key == u32::from(VK_F6.0),
                modifiers.0,
                modifiers.1,
                modifiers.2,
                modifiers.3,
            );
            // Log only accepted F6 presses: every keystroke hits this
            // callback, and routine keyboard activity must not be recorded.
            if accepted {
                log::info!(
                    "[reader-focus] source={source_label} focused={} picker_open={} fg_is_parent={}",
                    focused.load(Relaxed),
                    file_ipc::picker_is_open(),
                    GetForegroundWindow() == HWND(parent as *mut _)
                );
            }
            if !accepted || !has_focus(&focused, parent)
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
                            if should_transfer_focus(status.is_ok(), &value) {
                                post(&handle, move |app| {
                                    if !has_focus(&focused, parent) || !still_current(app, source_mount, id, &target) { return; }
                                    let Some(view) = app.get_webview(&target) else { return; };
                                    log::info!("[reader-focus] transferring {source} -> {target}");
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
    matches_focus_target(current_focus_target(app, source), id, target)
}

fn is_unmodified_f6_keydown(
    key_down: bool,
    key_is_f6: bool,
    control: bool,
    alt: bool,
    left_windows: bool,
    right_windows: bool,
) -> bool {
    key_down && key_is_f6 && !(control || alt || left_windows || right_windows)
}

fn should_transfer_focus(script_succeeded: bool, result: &str) -> bool {
    script_succeeded && result == "true"
}

fn matches_focus_target(
    current: Option<(Uuid, String)>,
    expected_mount: Uuid,
    expected_target: &str,
) -> bool {
    current.is_some_and(|(mount, target)| mount == expected_mount && target == expected_target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_unmodified_f6_keydown() {
        assert!(is_unmodified_f6_keydown(
            true, true, false, false, false, false
        ));
        assert!(!is_unmodified_f6_keydown(
            false, true, false, false, false, false
        ));
        assert!(!is_unmodified_f6_keydown(
            true, false, false, false, false, false
        ));
        assert!(!is_unmodified_f6_keydown(
            true, true, true, false, false, false
        ));
        assert!(!is_unmodified_f6_keydown(
            true, true, false, true, false, false
        ));
        assert!(!is_unmodified_f6_keydown(
            true, true, false, false, true, false
        ));
        assert!(!is_unmodified_f6_keydown(
            true, true, false, false, false, true
        ));
    }

    #[test]
    fn focus_transfer_requires_successful_positive_dom_probe() {
        assert!(should_transfer_focus(true, "true"));
        assert!(!should_transfer_focus(false, "true"));
        assert!(!should_transfer_focus(true, "false"));
        assert!(!should_transfer_focus(true, ""));
        assert!(!should_transfer_focus(true, "TRUE"));
    }

    #[test]
    fn stale_mount_or_changed_target_never_receives_focus() {
        let mount = Uuid::new_v4();
        let stale_mount = Uuid::new_v4();
        let current = Some((mount, "main".to_owned()));
        assert!(matches_focus_target(current.clone(), mount, "main"));
        assert!(!matches_focus_target(current.clone(), stale_mount, "main"));
        assert!(!matches_focus_target(current, mount, "reader"));
        assert!(!matches_focus_target(None, mount, "main"));
    }
}
