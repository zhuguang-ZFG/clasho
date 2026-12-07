//! Private OLE target for the child HWND only. Tauri's default drop handler
//! adds paths to app-wide file scopes; the reader must not use it.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::null_mut,
};
use tauri::{Manager, Webview};
use uuid::Uuid;
use windows::{
    core::{implement, Ref, Result},
    Win32::{
        Foundation::{HWND, LPARAM, POINTL},
        System::{
            Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
            Ole::{
                IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
                CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
            },
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::{
            Shell::{DragQueryFileW, HDROP},
            WindowsAndMessaging::EnumChildWindows,
        },
    },
};

use super::{file_ipc, post};

thread_local! {
    static TARGETS: RefCell<HashMap<Uuid, Vec<HWND>>> = RefCell::new(HashMap::new());
}

const FORMAT: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};
const MAX_DROP: u32 = 64;

#[implement(IDropTarget, Agile = false)]
struct ReaderDrop {
    view: Webview,
    accepts: Cell<bool>,
}

impl IDropTarget_Impl for ReaderDrop_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.accepts.set(
            data.as_ref()
                .is_some_and(|data| unsafe { data.QueryGetData(&FORMAT).is_ok() }),
        );
        self.set_effect(effect);
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.set_effect(effect);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.accepts.set(false);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.set_effect(effect);
        if !self.accepts.replace(false) || effect.is_null() || unsafe { *effect } != DROPEFFECT_COPY
        {
            return Ok(());
        }
        let Some(data) = data.as_ref() else {
            return Ok(());
        };
        // This is an OS CF_HDROP payload, not a DOM event or virtual-file stream.
        let Ok(mut medium) = (unsafe { data.GetData(&FORMAT) }) else {
            return Ok(());
        };
        let mut paths = Vec::new();
        let mut rejected = 0;
        unsafe {
            if medium.tymed == TYMED_HGLOBAL.0 as u32 {
                let drop = HDROP(medium.u.hGlobal.0);
                let count = DragQueryFileW(drop, u32::MAX, None);
                rejected = count.saturating_sub(MAX_DROP) as usize;
                for index in 0..count.min(MAX_DROP) {
                    let length = DragQueryFileW(drop, index, None);
                    if !(1..32767).contains(&length) {
                        rejected += 1;
                        continue;
                    }
                    let mut value = vec![0; length as usize + 1];
                    if DragQueryFileW(drop, index, Some(&mut value)) != length {
                        rejected += 1;
                        continue;
                    }
                    paths.push(PathBuf::from(OsString::from_wide(
                        &value[..length as usize],
                    )));
                }
            }
            ReleaseStgMedium(&mut medium);
        }
        if !paths.is_empty() || rejected != 0 {
            let view = self.view.clone();
            post(view.app_handle(), {
                let view = view.clone();
                move |_| file_ipc::report_drop(view, paths, rejected)
            });
        }
        Ok(())
    }
}

impl ReaderDrop {
    fn set_effect(&self, effect: *mut DROPEFFECT) {
        if !effect.is_null() {
            // OLE provides a writable in/out effect for the lifetime of the callback.
            unsafe {
                *effect = if self.accepts.get() && (*effect & DROPEFFECT_COPY) == DROPEFFECT_COPY {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT_NONE
                };
            }
        }
    }
}

pub(super) fn register(view: &Webview, mount: Uuid, parent: HWND) -> Result<()> {
    // The controller's parent is its dedicated Wry child wrapper, never the workbench HWND.
    let mut children = vec![parent];
    unsafe extern "system" fn remember(hwnd: HWND, value: LPARAM) -> windows::core::BOOL {
        unsafe { (&mut *(value.0 as *mut Vec<HWND>)).push(hwnd) };
        true.into()
    }
    unsafe {
        let _ = EnumChildWindows(
            Some(parent),
            Some(remember),
            LPARAM((&mut children as *mut Vec<HWND>) as isize),
        );
    }
    let mut registered = Vec::new();
    for hwnd in children {
        let target: IDropTarget = ReaderDrop {
            view: view.clone(),
            accepts: Cell::new(false),
        }
        .into();
        // Replace only registrations inside this exact reader child surface.
        unsafe {
            let _ = RevokeDragDrop(hwnd);
        }
        match unsafe { RegisterDragDrop(hwnd, &target) } {
            Ok(()) => registered.push(hwnd),
            Err(error) if hwnd == parent => return Err(error),
            Err(_) => {}
        }
    }
    TARGETS.with_borrow_mut(|targets| targets.insert(mount, registered));
    Ok(())
}

pub(super) fn revoke(mount: Uuid) {
    let handles = TARGETS.with_borrow_mut(|targets| targets.remove(&mount));
    for handle in handles.into_iter().flatten() {
        unsafe {
            let _ = RevokeDragDrop(handle);
        }
    }
}
