use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

/// Native confirm dialog. The webview's `window.confirm` is not shown by the
/// macOS WebView, so destructive actions ask through this instead.
#[tauri::command]
pub async fn cmd_confirm(
    app: AppHandle,
    title: String,
    message: String,
    confirm_label: String,
) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .message(message)
            .title(title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(confirm_label, "Cancel".into()))
            .blocking_show()
    })
    .await
    .map_err(|e| e.to_string())
}

/// Save-as dialog + write. Returns the saved path, or `None` if cancelled.
/// Blob downloads (`<a download>`) do nothing inside the macOS WebView.
#[tauri::command]
pub async fn cmd_save_text_file(
    app: AppHandle,
    default_name: String,
    extension: String,
    contents: String,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = app
            .dialog()
            .file()
            .set_file_name(&default_name)
            .add_filter(extension.to_uppercase(), &[extension.as_str()])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = picked.into_path().map_err(|e| e.to_string())?;
        std::fs::write(&path, contents).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Some(path.display().to_string()))
    })
    .await
    .map_err(|e| e.to_string())?
}
