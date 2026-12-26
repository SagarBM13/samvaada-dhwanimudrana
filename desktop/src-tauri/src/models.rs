//! The models folder: which files the app uses, removing files it no longer
//! uses, and clearing downloaded models.

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};

/// Log written by the local AI server; kept beside the models it serves.
pub const SERVER_LOG: &str = "llama-server.log";

pub fn models_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("models"))
}

/// Model files the current version downloads and loads.
pub fn current_model_files() -> [&'static str; 3] {
    [crate::stt::MODEL_FILE_NAME, crate::llm::local::STANDARD.file, crate::llm::local::LIGHT.file]
}

fn is_current(name: &str) -> bool {
    current_model_files()
        .iter()
        .any(|keep| name == *keep || name == format!("{keep}.part"))
}

/// Deletes files in `dir` that the current version does not use, such as
/// models from older versions. Downloads in progress are kept.
/// Returns the bytes freed.
pub fn remove_unused(dir: &Path) -> u64 {
    remove_files(dir, |name| !is_current(name) && name != SERVER_LOG)
}

/// Deletes every downloaded model (and partial download) in `dir`.
/// Returns the bytes freed.
pub fn remove_all(dir: &Path) -> u64 {
    remove_files(dir, |name| name != SERVER_LOG)
}

fn remove_files(dir: &Path, should_remove: impl Fn(&str) -> bool) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut freed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() || !should_remove(name) {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {
                log::info!("[models] removed {name}");
                freed += meta.len();
            }
            Err(e) => log::warn!("[models] couldn't remove {name}: {e}"),
        }
    }
    freed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(dir: &Path, name: &str) {
        std::fs::write(dir.join(name), b"x").unwrap();
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn removes_old_models_but_keeps_current_and_in_progress() {
        let dir = tempfile::tempdir().unwrap();
        let [stt, standard, light] = current_model_files();
        touch(dir.path(), stt);
        touch(dir.path(), light);
        touch(dir.path(), &format!("{standard}.part"));
        touch(dir.path(), "ggml-small-q5_1.bin");
        touch(dir.path(), "ggml-small-q5_1.bin.part");
        touch(dir.path(), SERVER_LOG);

        assert_eq!(remove_unused(dir.path()), 2);
        let mut expected = vec![stt.to_string(), light.to_string(), format!("{standard}.part"), SERVER_LOG.to_string()];
        expected.sort();
        assert_eq!(names(dir.path()), expected);

        assert_eq!(remove_all(dir.path()), 3);
        assert_eq!(names(dir.path()), vec![SERVER_LOG.to_string()]);
    }
}
