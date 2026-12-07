//! Track normal content size and maximization on GTK. Tao's Linux resize
//! events can include client-side decorations, but GTK takes content sizes.

use crate::main_window::{restore_position, LegacyMainGeometry, LABEL};
use crate::sync_utils::MutexExt;
use gtk::gdk::WindowState;
use gtk::prelude::{GtkWindowExt, ObjectExt, WidgetExt};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager, Window, WindowEvent, Wry};

#[derive(Clone, Copy, Deserialize, Serialize)]
struct ContentSize {
    width: i32,
    height: i32,
}

impl ContentSize {
    fn meets_minimum(self, minimum: (i32, i32)) -> bool {
        self.width >= minimum.0 && self.height >= minimum.1
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
struct Geometry {
    normal_size: Option<ContentSize>,
    maximized: bool,
    #[serde(default)]
    position: Option<[i32; 2]>,
}

struct SavedGeometry {
    path: PathBuf,
    geometry: Arc<Mutex<Geometry>>,
}

pub(crate) fn init() -> tauri::plugin::TauriPlugin<Wry> {
    tauri::plugin::Builder::new("linux-window-geometry")
        .setup(|app, _| {
            let directory = app.path().app_config_dir()?;
            let path = directory.join(".linux-window-geometry.json");
            app.manage(SavedGeometry {
                geometry: Arc::new(Mutex::new(read_geometry(&path, &directory))),
                path,
            });
            Ok(())
        })
        .on_window_ready(attach)
        .build()
}

fn read_geometry(path: &Path, directory: &Path) -> Geometry {
    let saved = match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(value) => {
                let can_migrate = value.get("position").is_none();
                match serde_json::from_value::<Geometry>(value) {
                    Ok(geometry) if !can_migrate => return geometry,
                    Ok(geometry) => Some(geometry),
                    Err(error) => {
                        log::warn!("无法解析 Linux 窗口几何: {error}");
                        return Geometry::default();
                    }
                }
            }
            Err(error) => {
                log::warn!("无法读取 Linux 窗口几何 JSON: {error}");
                return Geometry::default();
            }
        },
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => {
            log::warn!("无法读取 Linux 窗口几何: {error}");
            return Geometry::default();
        }
    };
    let legacy = LegacyMainGeometry::read(directory);
    let mut geometry = saved.unwrap_or_else(|| Geometry {
        // 旧通用记录混有装饰尺寸；只迁移最大化状态和位置。
        maximized: legacy.as_ref().is_some_and(|state| state.maximized),
        ..Geometry::default()
    });
    geometry.position = legacy.as_ref().map(LegacyMainGeometry::position);
    geometry
}

fn attach(window: Window<Wry>) {
    if window.label() != LABEL {
        return;
    }
    let app = window.app_handle();
    let saved = app.state::<SavedGeometry>();
    let Some(config) = app.config().app.windows.iter().find(|w| w.label == LABEL) else {
        return;
    };
    let minimum = (
        config.min_width.unwrap_or(1.0).ceil() as i32,
        config.min_height.unwrap_or(1.0).ceil() as i32,
    );

    let gtk_window = match window.gtk_window() {
        Ok(gtk_window) => gtk_window,
        Err(error) => {
            log::warn!("Failed to obtain GTK main window: {error}");
            return;
        }
    };

    let initial = *saved.geometry.lock_recover();
    if let Some(position) = initial.position {
        restore_position(&window, position);
    }
    let geometry = Arc::clone(&saved.geometry);
    let native = window.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Moved(_)) {
            record_position(&native, &geometry);
        }
    });
    if let Some(size) = initial.normal_size.filter(|s| s.meets_minimum(minimum)) {
        // Override Tao's pending config resize before the first map.
        gtk_window.resize(size.width, size.height);
    }

    let geometry = Arc::clone(&saved.geometry);
    gtk_window.connect_window_state_event(move |window, event| {
        if window.is_mapped() && event.changed_mask().contains(WindowState::MAXIMIZED) {
            geometry.lock_recover().maximized =
                event.new_window_state().contains(WindowState::MAXIMIZED);
        }
        gtk::glib::Propagation::Proceed
    });

    let fit_on_allocate = Rc::new(Cell::new(true));
    let fit_on_remap = Rc::clone(&fit_on_allocate);
    gtk_window.connect_unmap(move |_| fit_on_remap.set(true));
    let maximize_on_first_map = Rc::new(Cell::new(initial.maximized));
    let geometry = Arc::clone(&saved.geometry);
    gtk_window.connect_size_allocate(move |widget, _| {
        let Some(surface) = widget.window().filter(|_| widget.is_mapped()) else {
            return;
        };
        if fit_on_allocate.replace(false) {
            let gtk_window = widget.downgrade();
            let window = window.clone();
            let maximize_on_first_map = Rc::clone(&maximize_on_first_map);
            // Wait for GTK to finish the normal allocation before fitting or
            // maximizing so the compositor has a normal size to restore.
            gtk::glib::idle_add_local_once(move || {
                if let Some(gtk_window) = gtk_window.upgrade().filter(WidgetExt::is_mapped) {
                    crate::window_fit::fit_linux_window(&window, &gtk_window);
                    if maximize_on_first_map.get() {
                        let gtk_window = gtk_window.downgrade();
                        // TODO: Replace this delay when GTK/Tao exposes a signal that
                        // the compositor accepted the normal window geometry.
                        gtk::glib::timeout_add_local_once(Duration::from_millis(150), move || {
                            if let Some(gtk_window) =
                                gtk_window.upgrade().filter(WidgetExt::is_mapped)
                            {
                                if maximize_on_first_map.replace(false) {
                                    gtk_window.maximize();
                                }
                            }
                        });
                    }
                }
            });
        }
        if !surface
            .state()
            .intersects(WindowState::MAXIMIZED | WindowState::ICONIFIED | WindowState::FULLSCREEN)
        {
            let (width, height) = widget.size();
            let size = ContentSize { width, height };
            if size.meets_minimum(minimum) {
                geometry.lock_recover().normal_size = Some(size);
            }
        }
    });
}

fn record_position(window: &Window, geometry: &Mutex<Geometry>) {
    if matches!(window.is_minimized(), Ok(false))
        && matches!(window.is_maximized(), Ok(false))
        && matches!(window.is_fullscreen(), Ok(false))
    {
        if let Ok(position) = window.outer_position() {
            geometry.lock_recover().position = Some([position.x, position.y]);
        }
    }
}

pub(crate) fn save(app: &AppHandle) {
    let saved = app.state::<SavedGeometry>();
    let Some(window) = crate::main_window::native(app, "保存 Linux 窗口几何") else {
        return;
    };
    record_position(&window, &saved.geometry);
    let geometry = saved.geometry.lock_recover();
    match serde_json::to_vec(&*geometry) {
        Ok(bytes) => {
            if let Err(error) = crate::config::atomic_write(&saved.path, &bytes) {
                log::warn!("Failed to save Linux window geometry: {error}");
            }
        }
        Err(error) => log::warn!("Failed to encode Linux window geometry: {error}"),
    }
}
