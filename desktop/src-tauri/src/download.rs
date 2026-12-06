//! Verified model downloads, shared by the Whisper and local-AI models.
//!
//! A model is written to `<dest>.part`, checked against its published size
//! and SHA-256, and only then renamed to `dest`. So `dest` existing means a
//! complete, correct file; an interrupted or damaged download never looks
//! installed.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// A downloadable model file and the facts used to verify it.
pub struct ModelFile {
    pub url: &'static str,
    pub sha256: &'static str,
    pub size_bytes: u64,
}

impl ModelFile {
    /// True when `path` holds a file of the expected size. Cheap enough for
    /// every launch; the full checksum is verified when downloading.
    pub fn is_installed(&self, path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == self.size_bytes)
    }

    /// Removes a file at `path` that is not a complete copy (for example one
    /// written by an older version that downloaded in place). Returns whether
    /// a damaged file was removed.
    pub fn remove_if_damaged(&self, path: &Path) -> bool {
        if path.exists() && !self.is_installed(path) {
            log::warn!("[download] removing incomplete model file {}", path.display());
            return std::fs::remove_file(path).is_ok();
        }
        false
    }

    /// Downloads to `dest`, calling `on_progress(percent)` as it changes.
    /// Error messages are written for the person using the app.
    pub async fn download(&self, dest: &Path, mut on_progress: impl FnMut(u8)) -> Result<(), String> {
        use futures_util::StreamExt;
        use tokio::io::AsyncWriteExt;

        if let Some(dir) = dest.parent() {
            tokio::fs::create_dir_all(dir)
                .await
                .map_err(|e| format!("Couldn't create the models folder: {e}"))?;
        }
        let part = part_path(dest);

        log::info!("[download] {} -> {}", self.url, dest.display());
        let resp = reqwest::get(self.url)
            .await
            .map_err(|e| format!("Couldn't reach the download server. Check your internet connection. ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("The download server returned HTTP {}.", resp.status()));
        }

        let mut file = tokio::fs::File::create(&part)
            .await
            .map_err(|e| format!("Couldn't save the model file: {e}"))?;
        let mut hasher = Sha256::new();
        let mut done: u64 = 0;
        let mut last_pct = u8::MAX;
        let mut stream = resp.bytes_stream();
        let result: Result<(), String> = async {
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| format!("The download was interrupted. ({e})"))?;
                hasher.update(&chunk);
                file.write_all(&chunk)
                    .await
                    .map_err(|e| format!("Couldn't save the model file (is the disk full?): {e}"))?;
                done += chunk.len() as u64;
                let pct = ((done * 100) / self.size_bytes.max(1)).min(100) as u8;
                if pct != last_pct {
                    last_pct = pct;
                    on_progress(pct);
                }
            }
            file.flush().await.map_err(|e| e.to_string())
        }
        .await;
        drop(file);

        let verified = result.and_then(|()| {
            let digest = format!("{:x}", hasher.finalize());
            if done == self.size_bytes && digest == self.sha256 {
                Ok(())
            } else {
                Err(format!("The downloaded model was damaged (got {done} bytes). Please try again."))
            }
        });
        if let Err(e) = verified {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(e);
        }
        tokio::fs::rename(&part, dest)
            .await
            .map_err(|e| format!("Couldn't finish saving the model: {e}"))
    }
}

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: ModelFile = ModelFile { url: "https://example.invalid/m.bin", sha256: "x", size_bytes: 4 };

    #[test]
    fn only_a_full_size_file_counts_as_installed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.bin");
        assert!(!FILE.is_installed(&path));
        std::fs::write(&path, b"abc").unwrap();
        assert!(!FILE.is_installed(&path));
        std::fs::write(&path, b"abcd").unwrap();
        assert!(FILE.is_installed(&path));
    }

    #[test]
    fn damaged_files_are_removed_and_complete_ones_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.bin");
        std::fs::write(&path, b"ab").unwrap();
        assert!(FILE.remove_if_damaged(&path));
        assert!(!path.exists());
        std::fs::write(&path, b"abcd").unwrap();
        assert!(!FILE.remove_if_damaged(&path));
        assert!(path.exists());
    }

    #[test]
    fn part_file_sits_next_to_the_destination() {
        assert_eq!(part_path(Path::new("/m/a.gguf")), PathBuf::from("/m/a.gguf.part"));
    }

    /// Real network download of the Whisper model through the same path the
    /// app uses. Run with `cargo test -- --ignored real_whisper_download`.
    #[tokio::test]
    #[ignore = "downloads 190 MB"]
    async fn real_whisper_download_is_verified_and_moved_into_place() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(crate::stt::MODEL_FILE_NAME);
        let mut last = 0u8;
        crate::stt::MODEL.download(&dest, |p| last = p).await.unwrap();
        assert_eq!(last, 100);
        assert!(crate::stt::MODEL.is_installed(&dest));
        assert!(!part_path(&dest).exists());
    }

    #[tokio::test]
    #[ignore = "needs network"]
    async fn bad_checksum_is_rejected_and_leaves_nothing_behind() {
        // Real URL, wrong checksum: the download must fail and clean up.
        let file = ModelFile {
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/README.md",
            sha256: "0000",
            size_bytes: 1,
        };
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("readme.md");
        let err = file.download(&dest, |_| {}).await.unwrap_err();
        assert!(err.contains("damaged"), "{err}");
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
    }
}
