//! 主窗口原生操作与主渲染器通知分离。

use serde::Deserialize;
use tauri::{AppHandle, Manager, PhysicalPosition, Window};

pub(crate) const LABEL: &str = "main";

pub(crate) fn native(app: &AppHandle, operation: &str) -> Option<Window> {
    let window = app.get_window(LABEL);
    if window.is_none() && !crate::lightweight::is_lightweight_mode() {
        log::warn!("无法{operation}：主窗口不存在");
    }
    window
}

pub(crate) fn notify_renderer(app: &AppHandle, event: &str) {
    use tauri::{Emitter, EventTarget};

    if let Some(webview) = app.get_webview(LABEL) {
        if let Err(error) = webview.emit_to(EventTarget::webview(LABEL), event, ()) {
            log::warn!("无法向主渲染器发送 {event}: {error}");
        }
    } else if !crate::lightweight::is_lightweight_mode() {
        log::warn!("无法发送 {event}：主渲染器不存在");
    }
}

pub(crate) fn notify_visibility(window: &Window) {
    use tauri::{Emitter, EventTarget};

    if let Err(error) = window.emit_to(
        EventTarget::window(LABEL),
        "main-window-visibility-changed",
        (),
    ) {
        log::warn!("无法通知主窗口可见性变化: {error}");
    }
}

#[derive(Deserialize)]
pub(crate) struct LegacyMainGeometry {
    #[cfg(not(target_os = "linux"))]
    pub width: u32,
    #[cfg(not(target_os = "linux"))]
    pub height: u32,
    x: i32,
    y: i32,
    prev_x: i32,
    prev_y: i32,
    pub maximized: bool,
}

impl LegacyMainGeometry {
    pub(crate) fn read(directory: &std::path::Path) -> Option<Self> {
        #[derive(Deserialize)]
        struct LegacyFile {
            main: Option<LegacyMainGeometry>,
        }

        let bytes = match std::fs::read(directory.join(".window-state.json")) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => {
                log::warn!("无法读取旧版主窗口几何: {error}");
                return None;
            }
        };
        match serde_json::from_slice::<LegacyFile>(&bytes) {
            Ok(file) => file.main,
            Err(error) => {
                log::warn!("无法解析旧版主窗口几何: {error}");
                None
            }
        }
    }

    pub(crate) fn position(&self) -> [i32; 2] {
        if self.maximized {
            [self.prev_x, self.prev_y]
        } else {
            [self.x, self.y]
        }
    }
}

pub(crate) fn restore_position(window: &Window, [x, y]: [i32; 2]) {
    // 和保存的外框位置统一使用物理像素；macOS 和 GTK 的点查询接收逻辑坐标。
    let on_screen = window.available_monitors().is_ok_and(|monitors| {
        monitors.iter().any(|monitor| {
            let origin = monitor.position();
            let size = monitor.size();
            x >= origin.x
                && y >= origin.y
                && i64::from(x) < i64::from(origin.x) + i64::from(size.width)
                && i64::from(y) < i64::from(origin.y) + i64::from(size.height)
        })
    });
    if on_screen {
        if let Err(error) = window.set_position(PhysicalPosition::new(x, y)) {
            log::warn!("无法恢复主窗口位置: {error}");
        }
    }
}
