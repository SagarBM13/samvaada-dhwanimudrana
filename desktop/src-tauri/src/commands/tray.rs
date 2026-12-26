//! Menu bar (macOS) / notification area (Windows) icon with recording controls.
//! Menu choices are forwarded to the main window, which owns the recording.

use serde::Deserialize;
#[cfg(any(target_os = "macos", test))]
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Wry};

use super::nub::cmd_focus_main_window;

/// Main window event carrying the chosen menu action (see [`Action`]).
pub const TRAY_ACTION_EVENT: &str = "tray-action";
const TRAY_ID: &str = "recorder";
const MAIN_WINDOW: &str = "main";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrayStatus {
    Idle,
    Recording,
    Paused,
}

/// Menu item ids; also the action names sent to the main window.
mod action {
    pub const START: &str = "start";
    pub const PAUSE: &str = "pause";
    pub const RESUME: &str = "resume";
    pub const STOP: &str = "stop";
    pub const OPEN: &str = "open";
    pub const SETTINGS: &str = "settings";
    pub const UPDATES: &str = "updates";
    pub const QUIT: &str = "quit";
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&build_menu(app, TrayStatus::Idle)?)
        .tooltip("Meeting Recorder")
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| handle(app, event.id.as_ref()));
    with_icon(builder, app).build(app)?;
    Ok(())
}

/// Updates the menu to match the recording state.
#[tauri::command]
pub fn cmd_set_tray_status(app: AppHandle, status: TrayStatus) -> Result<(), String> {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return Ok(()) };
    let menu = build_menu(&app, status).map_err(|e| e.to_string())?;
    tray.set_menu(Some(menu)).map_err(|e| e.to_string())?;
    let tooltip = match status {
        TrayStatus::Idle => "Meeting Recorder",
        TrayStatus::Recording => "Meeting Recorder: recording",
        TrayStatus::Paused => "Meeting Recorder: paused",
    };
    tray.set_tooltip(Some(tooltip)).map_err(|e| e.to_string())
}

fn build_menu(app: &AppHandle, status: TrayStatus) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, label: &str| MenuItem::with_id(app, id, label, true, None::<&str>);
    let state_label = match status {
        TrayStatus::Idle => "Not recording",
        TrayStatus::Recording => "Recording",
        TrayStatus::Paused => "Recording paused",
    };
    let state = MenuItem::with_id(app, "state", state_label, false, None::<&str>)?;
    let separator = || PredefinedMenuItem::separator(app);

    let controls = match status {
        TrayStatus::Idle => vec![item(action::START, "Start new note")?],
        TrayStatus::Recording => vec![item(action::PAUSE, "Pause recording")?, item(action::STOP, "Stop recording")?],
        TrayStatus::Paused => vec![item(action::RESUME, "Resume recording")?, item(action::STOP, "Stop recording")?],
    };

    let menu = Menu::new(app)?;
    menu.append(&state)?;
    for control in &controls {
        menu.append(control)?;
    }
    menu.append(&separator()?)?;
    menu.append(&item(action::OPEN, "Open Meeting Recorder")?)?;
    menu.append(&item(action::SETTINGS, "Settings…")?)?;
    menu.append(&item(action::UPDATES, "Check for updates…")?)?;
    menu.append(&separator()?)?;
    menu.append(&item(action::QUIT, "Quit Meeting Recorder")?)?;
    Ok(menu)
}

fn handle(app: &AppHandle, id: &str) {
    let shows_window = matches!(id, action::START | action::OPEN | action::SETTINGS | action::UPDATES);
    if shows_window {
        if let Err(e) = cmd_focus_main_window(app.clone()) {
            log::warn!("[tray] could not show the main window: {e}");
        }
    }
    if id == action::OPEN {
        return;
    }
    if app.emit_to(MAIN_WINDOW, TRAY_ACTION_EVENT, id).is_err() && id == action::QUIT {
        app.exit(0);
    }
}

#[cfg(target_os = "macos")]
fn with_icon(builder: TrayIconBuilder<Wry>, _app: &AppHandle) -> TrayIconBuilder<Wry> {
    builder.icon(bars_icon()).icon_as_template(true)
}

#[cfg(not(target_os = "macos"))]
fn with_icon(builder: TrayIconBuilder<Wry>, app: &AppHandle) -> TrayIconBuilder<Wry> {
    match app.default_window_icon() {
        Some(icon) => builder.icon(icon.clone()),
        None => builder,
    }
}

/// Edge length of the menu bar icon in pixels (18 pt at 2x).
#[cfg(any(target_os = "macos", test))]
const ICON_SIZE: usize = 36;

/// Three rounded audio bars, black on transparent; macOS tints template icons
/// to match the menu bar.
#[cfg(any(target_os = "macos", test))]
fn bars_icon() -> Image<'static> {
    const BAR_WIDTH: f32 = 6.0;
    const GAP: f32 = 4.0;
    const HEIGHTS: [f32; 3] = [14.0, 26.0, 18.0];

    let total = 3.0 * BAR_WIDTH + 2.0 * GAP;
    let left = (ICON_SIZE as f32 - total) / 2.0;
    let mid = ICON_SIZE as f32 / 2.0;
    let radius = BAR_WIDTH / 2.0;
    let mut rgba = vec![0u8; ICON_SIZE * ICON_SIZE * 4];

    for (i, height) in HEIGHTS.iter().enumerate() {
        let cx = left + i as f32 * (BAR_WIDTH + GAP) + radius;
        let half_straight = (height / 2.0 - radius).max(0.0);
        for y in 0..ICON_SIZE {
            for x in 0..ICON_SIZE {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let dy = ((py - mid).abs() - half_straight).max(0.0);
                let distance = ((px - cx).powi(2) + dy.powi(2)).sqrt();
                let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0);
                let alpha = &mut rgba[(y * ICON_SIZE + x) * 4 + 3];
                *alpha = (*alpha).max((coverage * 255.0) as u8);
            }
        }
    }
    Image::new_owned(rgba, ICON_SIZE as u32, ICON_SIZE as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_bar_icon_draws_three_separate_bars() {
        let icon = bars_icon();
        let alpha = |x: usize, y: usize| icon.rgba()[(y * ICON_SIZE + x) * 4 + 3];
        let mid = ICON_SIZE / 2;
        let row: Vec<bool> = (0..ICON_SIZE).map(|x| alpha(x, mid) > 128).collect();
        let bars = row.windows(2).filter(|w| !w[0] && w[1]).count();
        assert_eq!(bars, 3);
        assert_eq!(alpha(mid, 0), 0, "middle bar stays inside the icon");
        assert!(alpha(mid, mid - 10) > 128, "middle bar is the tallest");
    }
}
