use std::sync::atomic::{AtomicBool, Ordering};

use tauri::Manager;

static LIGHTWEIGHT_MODE: AtomicBool = AtomicBool::new(false);

pub fn enter_lightweight_mode(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = crate::main_window::native(app, "进入轻量模式") {
        #[cfg(target_os = "windows")]
        crate::document_reader::release_for_window(app);
        crate::save_window_state_before_exit(app);
        window
            .destroy()
            .map_err(|e| format!("销毁主窗口失败: {e}"))?;
    } else if !is_lightweight_mode() {
        return Err("主窗口不存在，无法进入轻量模式".into());
    }
    #[cfg(target_os = "macos")]
    crate::tray::apply_tray_policy(app, false);

    LIGHTWEIGHT_MODE.store(true, Ordering::Release);
    crate::session_manager::cache::global().set_enabled(false);
    persist_lightweight_mode(true);
    // 托盘面板也是一个 WebView：收着的当场释放，开着的（在面板里点的轻量模式）收起时释放。
    crate::tray_panel::release_if_lightweight(app);
    crate::tray::refresh_tray_menu(app);
    log::info!("进入轻量模式");
    Ok(())
}

pub fn exit_lightweight_mode(app: &tauri::AppHandle) -> Result<(), String> {
    use tauri::WebviewWindowBuilder;

    let (window, source) = if let Some(window) = app.get_window(crate::main_window::LABEL) {
        (window, "lightweight-exit")
    } else {
        let window_config = app
            .config()
            .app
            .windows
            .iter()
            .find(|w| w.label == crate::main_window::LABEL)
            .ok_or("主窗口配置未找到")?;
        let window = WebviewWindowBuilder::from_config(app, window_config)
            .map_err(|e| format!("加载主窗口配置失败: {e}"))?
            .build()
            .map_err(|e| format!("创建主窗口失败: {e}"))?
            .as_ref()
            .window();
        #[cfg(not(target_os = "linux"))]
        crate::window_geometry::restore(&window);
        (window, "lightweight-recreated")
    };
    crate::tray::reveal_main_window(&window, source);

    LIGHTWEIGHT_MODE.store(false, Ordering::Release);
    crate::session_manager::cache::global().set_enabled(true);
    persist_lightweight_mode(false);
    crate::tray::refresh_tray_menu(app);
    log::info!("退出轻量模式");
    Ok(())
}

/// 记进 settings.json，下次启动按它恢复；写失败只记日志，不影响这次切换。
fn persist_lightweight_mode(enabled: bool) {
    if let Err(e) = crate::settings::set_lightweight_mode(enabled) {
        log::warn!("保存轻量模式状态失败: {e}");
    }
}

pub fn is_lightweight_mode() -> bool {
    LIGHTWEIGHT_MODE.load(Ordering::Acquire)
}
