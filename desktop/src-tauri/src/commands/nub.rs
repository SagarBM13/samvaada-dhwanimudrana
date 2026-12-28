use std::time::Duration;

use tauri::{AppHandle, Emitter, LogicalPosition, Manager, WebviewWindow};

use crate::storage::{get_setting, set_setting, Database};

/// Label of the floating recording pill window declared in tauri.conf.json.
pub const NUB_LABEL: &str = "nub";
/// Gap between the top of the work area (below the menu bar) and the pill.
const TOP_MARGIN: f64 = 8.0;
/// Pill window size, and the size with the live transcript panel open.
const COLLAPSED: (f64, f64) = (192.0, 76.0);
const EXPANDED: (f64, f64) = (320.0, 396.0);
/// Setting holding where the user last left the pill: its top-left corner
/// as "x,y" in points from the top-left of the main display.
const POSITION_KEY: &str = "nub.top_left";

/// The pill's real top-left corner, read from the native window frame.
#[cfg(target_os = "macos")]
fn current_top_left(nub: &WebviewWindow) -> Option<(f64, f64)> {
    use objc2::{class, msg_send, runtime::AnyObject};
    use objc2_foundation::NSRect;

    let ptr = nub.ns_window().ok()? as *mut AnyObject;
    unsafe {
        let window = &*ptr;
        let frame: NSRect = msg_send![window, frame];
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        let main: *mut AnyObject = msg_send![&*screens, firstObject];
        if main.is_null() {
            return None;
        }
        let main_frame: NSRect = msg_send![&*main, frame];
        let top = main_frame.size.height - (frame.origin.y + frame.size.height);
        Some((frame.origin.x, top))
    }
}

#[cfg(not(target_os = "macos"))]
fn current_top_left(nub: &WebviewWindow) -> Option<(f64, f64)> {
    let scale = nub.scale_factor().ok()?;
    let pos = nub.outer_position().ok()?.to_logical::<f64>(scale);
    Some((pos.x, pos.y))
}

fn save_position(app: &AppHandle, nub: &WebviewWindow) {
    let Some((x, y)) = current_top_left(nub) else { return };
    if let Some(db) = app.try_state::<Database>() {
        let _ = set_setting(&db, POSITION_KEY, Some(&format!("{x:.0},{y:.0}")));
    }
}

fn saved_position(app: &AppHandle) -> Option<(f64, f64)> {
    let db = app.try_state::<Database>()?;
    let value = get_setting(&db, POSITION_KEY).ok()??;
    let (x, y) = value.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// True when the point lies on a connected display.
fn on_some_display(app: &AppHandle, (x, y): (f64, f64)) -> bool {
    app.available_monitors().unwrap_or_default().iter().any(|m| {
        let scale = m.scale_factor();
        let pos = m.position().to_logical::<f64>(scale);
        let size = m.size().to_logical::<f64>(scale);
        x >= pos.x && x < pos.x + size.width - 40.0 && y >= pos.y && y < pos.y + size.height - 40.0
    })
}

/// Pill window event: whether the pointer is over the pill window.
pub const NUB_HOVER_EVENT: &str = "nub-hover";
const HOVER_POLL: Duration = Duration::from_millis(50);

/// Opens (larger window) or closes the live transcript panel under the pill,
/// keeping the pill where it is.
#[tauri::command]
pub fn cmd_set_nub_expanded(app: AppHandle, expanded: bool) -> Result<(), String> {
    let nub = app
        .get_webview_window(NUB_LABEL)
        .ok_or_else(|| format!("window '{NUB_LABEL}' is not configured"))?;
    let (width, height) = if expanded { EXPANDED } else { COLLAPSED };
    resize_keeping_top_center(&nub, width, height)
}

/// Resizes the window around its top-centre point, so the pill stays put.
#[cfg(target_os = "macos")]
fn resize_keeping_top_center(nub: &WebviewWindow, width: f64, height: f64) -> Result<(), String> {
    use objc2::{msg_send, runtime::AnyObject};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    let ptr = nub.ns_window().map_err(|e| e.to_string())? as *mut AnyObject;
    unsafe {
        let window = &*ptr;
        let frame: NSRect = msg_send![window, frame];
        let top = frame.origin.y + frame.size.height;
        let center_x = frame.origin.x + frame.size.width / 2.0;
        let next = NSRect::new(
            NSPoint::new(center_x - width / 2.0, top - height),
            NSSize::new(width, height),
        );
        let _: () = msg_send![window, setFrame: next, display: true];
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn resize_keeping_top_center(nub: &WebviewWindow, width: f64, height: f64) -> Result<(), String> {
    let scale = nub.scale_factor().unwrap_or(1.0);
    let pos = nub.outer_position().map_err(|e| e.to_string())?.to_logical::<f64>(scale);
    let old = nub.outer_size().map_err(|e| e.to_string())?.to_logical::<f64>(scale);
    nub.set_size(tauri::LogicalSize::new(width, height))
        .map_err(|e| e.to_string())?;
    nub.set_position(LogicalPosition::new(pos.x + (old.width - width) / 2.0, pos.y))
        .map_err(|e| e.to_string())
}

/// Tells the pill window when the pointer enters or leaves it. A window that
/// is not focused gets no reliable hover events from the web view, so the
/// pointer is checked natively instead.
pub fn spawn_hover_watcher(app: AppHandle) {
    use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

    let last = Arc::new(AtomicBool::new(false));
    std::thread::spawn(move || loop {
        std::thread::sleep(HOVER_POLL);
        let handle = app.clone();
        let last = Arc::clone(&last);
        let _ = app.run_on_main_thread(move || {
            let inside = pointer_over_nub(&handle);
            if last.swap(inside, Ordering::SeqCst) != inside {
                let _ = handle.emit_to(NUB_LABEL, NUB_HOVER_EVENT, inside);
            }
        });
    });
}

#[cfg(target_os = "macos")]
fn pointer_over_nub(app: &AppHandle) -> bool {
    use objc2::{class, msg_send, runtime::AnyObject};
    use objc2_foundation::{NSPoint, NSRect};

    let Some(nub) = app.get_webview_window(NUB_LABEL) else { return false };
    let Ok(ptr) = nub.ns_window() else { return false };
    unsafe {
        let window = &*(ptr as *mut AnyObject);
        let visible: bool = msg_send![window, isVisible];
        if !visible {
            return false;
        }
        let frame: NSRect = msg_send![window, frame];
        let mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
        mouse.x >= frame.origin.x
            && mouse.x <= frame.origin.x + frame.size.width
            && mouse.y >= frame.origin.y
            && mouse.y <= frame.origin.y + frame.size.height
    }
}

#[cfg(not(target_os = "macos"))]
fn pointer_over_nub(_app: &AppHandle) -> bool {
    false
}

/// Shows the floating recording pill (without taking focus) or hides it.
#[tauri::command]
pub fn cmd_set_nub_visible(app: AppHandle, visible: bool) -> Result<(), String> {
    let nub = app
        .get_webview_window(NUB_LABEL)
        .ok_or_else(|| format!("window '{NUB_LABEL}' is not configured"))?;
    if !visible {
        log::info!("[nub] hide");
        if nub.is_visible().unwrap_or(false) {
            save_position(&app, &nub);
        }
        nub.hide().map_err(|e| e.to_string())?;
        return resize_keeping_top_center(&nub, COLLAPSED.0, COLLAPSED.1);
    }
    if !nub.is_visible().unwrap_or(false) {
        match saved_position(&app).filter(|p| on_some_display(&app, *p)) {
            Some((x, y)) => nub
                .set_position(LogicalPosition::new(x, y))
                .map_err(|e| e.to_string())?,
            None => place_top_center(&app, &nub)?,
        }
    }
    #[cfg(target_os = "macos")]
    show_on_all_spaces(&nub)?;
    #[cfg(not(target_os = "macos"))]
    nub.show().map_err(|e| e.to_string())?;
    log::info!(
        "[nub] show at {:?} size {:?} visible={:?}",
        nub.outer_position().ok(),
        nub.outer_size().ok(),
        nub.is_visible().ok()
    );
    Ok(())
}

/// Centres the pill at the top of the display that holds the main window.
fn place_top_center(app: &AppHandle, nub: &WebviewWindow) -> Result<(), String> {
    let monitor = app
        .get_webview_window("main")
        .and_then(|w| w.current_monitor().ok().flatten())
        .or_else(|| nub.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return Ok(());
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    log::info!(
        "[nub] monitor pos {:?} size {:?} work_area {:?} scale {scale}",
        monitor.position(),
        monitor.size(),
        area
    );
    let area_pos = area.position.to_logical::<f64>(scale);
    let area_size = area.size.to_logical::<f64>(scale);
    let nub_size = nub
        .outer_size()
        .map_err(|e| e.to_string())?
        .to_logical::<f64>(nub.scale_factor().unwrap_or(scale));
    let x = area_pos.x + (area_size.width - nub_size.width) / 2.0;
    let y = area_pos.y + TOP_MARGIN;
    nub.set_position(LogicalPosition::new(x, y))
        .map_err(|e| e.to_string())
}

/// Shows the pill on every space, including other apps' full-screen spaces.
/// Only a non-activating panel may appear there, so the window is turned into
/// one (once) and ordered in without activating the app.
#[cfg(target_os = "macos")]
fn show_on_all_spaces(nub: &WebviewWindow) -> Result<(), String> {
    use std::sync::Once;
    use objc2::{msg_send, runtime::{AnyClass, AnyObject}};

    const NONACTIVATING_PANEL: usize = 1 << 7;
    const CAN_JOIN_ALL_SPACES: usize = 1 << 0;
    const STATIONARY: usize = 1 << 4;
    const IGNORES_CYCLE: usize = 1 << 6;
    const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
    const STATUS_WINDOW_LEVEL: isize = 25;
    static MAKE_PANEL: Once = Once::new();

    let ptr = nub.ns_window().map_err(|e| e.to_string())? as *mut AnyObject;
    let panel_class = AnyClass::get(c"NSPanel").ok_or("NSPanel is unavailable")?;
    unsafe {
        let window = &*ptr;
        MAKE_PANEL.call_once(|| {
            objc2::ffi::object_setClass(ptr, panel_class);
            let mask: usize = msg_send![window, styleMask];
            let _: () = msg_send![window, setStyleMask: mask | NONACTIVATING_PANEL];
            let _: () = msg_send![window, setFloatingPanel: true];
            let _: () = msg_send![window, setHidesOnDeactivate: false];
            let _: () = msg_send![window, setBecomesKeyOnlyIfNeeded: true];
            let behavior = CAN_JOIN_ALL_SPACES | STATIONARY | IGNORES_CYCLE | FULL_SCREEN_AUXILIARY;
            let _: () = msg_send![window, setCollectionBehavior: behavior];
            let _: () = msg_send![window, setLevel: STATUS_WINDOW_LEVEL];
            log::info!("[nub] converted to a non-activating panel");
        });
        let _: () = msg_send![window, orderFrontRegardless];
    }
    Ok(())
}

/// Brings the main window to the front (the pill's audio-bars button).
#[tauri::command]
pub fn cmd_focus_main_window(app: AppHandle) -> Result<(), String> {
    let main = app
        .get_webview_window("main")
        .ok_or_else(|| "main window not found".to_string())?;
    let _ = main.unminimize();
    main.show().map_err(|e| e.to_string())?;
    main.set_focus().map_err(|e| e.to_string())
}
