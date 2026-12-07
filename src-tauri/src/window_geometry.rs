//! 保存主窗口的常态几何，最大化状态单独记录。

use crate::main_window::{restore_position, LegacyMainGeometry};
use crate::sync_utils::MutexExt;
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, PhysicalSize, Window, WindowEvent, Wry};

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
struct Geometry {
    position: Option<[i32; 2]>,
    size: Option<[u32; 2]>,
    maximized: bool,
}

struct Store {
    path: PathBuf,
    geometry: Mutex<Geometry>,
}

pub(crate) fn init() -> tauri::plugin::TauriPlugin<Wry> {
    tauri::plugin::Builder::new("main-window-geometry")
        .setup(|app, _| {
            let directory = app.path().app_config_dir()?;
            let path = directory.join(".main-window-geometry.json");
            app.manage(Store {
                geometry: Mutex::new(load(&directory, &path)),
                path,
            });
            Ok(())
        })
        .build()
}

fn load(directory: &Path, path: &Path) -> Geometry {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            log::warn!("Cannot decode main window geometry: {error}");
            Geometry::default()
        }),
        Err(error) if error.kind() == ErrorKind::NotFound => LegacyMainGeometry::read(directory)
            .map(|legacy| Geometry {
                position: Some(legacy.position()),
                size: Some([legacy.width, legacy.height]),
                maximized: legacy.maximized,
            })
            .unwrap_or_default(),
        Err(error) => {
            log::warn!("Cannot read main window geometry: {error}");
            Geometry::default()
        }
    }
}

pub(crate) fn restore(window: &Window) {
    let handle = window.clone();
    if let Err(error) = window.run_on_main_thread(move || restore_on_main_thread(&handle)) {
        log::warn!("无法在主线程恢复主窗口几何: {error}");
    }
}

fn restore_on_main_thread(window: &Window) {
    let geometry = *window.state::<Store>().geometry.lock_recover();
    if let Some(position) = geometry.position {
        restore_position(window, position);
    }
    if let Some([width, height]) = geometry.size.filter(|&[w, h]| w > 0 && h > 0) {
        if let Err(error) = window.set_size(PhysicalSize::new(width, height)) {
            log::warn!("无法恢复主窗口尺寸: {error}");
        }
    }
    crate::window_fit::fit_to_work_area(window);
    // 记录常态尺寸，即使窗口随即最大化或旧显示器不再可用。
    observe(window);
    if geometry.maximized {
        if let Err(error) = window.maximize() {
            log::warn!("无法恢复主窗口最大化状态: {error}");
        }
    }
    let handle = window.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
            observe(&handle);
        }
        if matches!(event, WindowEvent::ScaleFactorChanged { .. }) {
            // Tao 在回调返回后才应用新 DPI 的原生几何，不能在回调内调整旧几何。
            let window = handle.clone();
            tauri::async_runtime::spawn(async move {
                let handle = window.clone();
                if let Err(error) = window.run_on_main_thread(move || {
                    crate::window_fit::fit_to_work_area(&handle);
                    observe(&handle);
                }) {
                    log::warn!("无法在 DPI 变化后修正主窗口几何: {error}");
                }
            });
        }
    });
}

fn observe(window: &Window) {
    if !matches!(window.is_minimized(), Ok(false)) || !matches!(window.is_fullscreen(), Ok(false)) {
        return;
    }
    let Ok(maximized) = window.is_maximized() else {
        return;
    };
    let size = if maximized {
        None
    } else {
        window.inner_size().ok()
    };
    let position = if maximized {
        None
    } else {
        window.outer_position().ok()
    };
    let store = window.state::<Store>();
    let mut geometry = store.geometry.lock_recover();
    geometry.maximized = maximized;
    if let Some(size) = size.filter(|size| size.width > 0 && size.height > 0) {
        geometry.size = Some([size.width, size.height]);
    }
    if let Some(position) = position {
        geometry.position = Some([position.x, position.y]);
    }
}

pub(crate) fn save(app: &AppHandle) {
    let Some(window) = crate::main_window::native(app, "保存窗口几何") else {
        // 进入轻量模式时已在销毁之前保存。
        return;
    };
    observe(&window);
    let store = app.state::<Store>();
    let geometry = store.geometry.lock_recover();
    if let Err(error) = serde_json::to_vec(&*geometry)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            crate::config::atomic_write(&store.path, &bytes).map_err(|error| error.to_string())
        })
    {
        log::warn!("无法保存主窗口几何: {error}");
    }
}
