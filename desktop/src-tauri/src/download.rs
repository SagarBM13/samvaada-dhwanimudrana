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
    /// An interrupted or stalled download keeps its partial file, and the
    /// next attempt continues from there; the whole file is still checked
    /// against the published size and SHA-256 before it is used.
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
        let (mut hasher, mut done) = self.resume_point(&part).await;

        log::info!("[download] {} -> {} (from byte {done})", self.url, dest.display());
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .map_err(|e| e.to_string())?;
        let mut request = http.get(self.url);
        if done > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={done}-"));
        }
        let resp = request
            .send()
            .await
            .map_err(|e| format!("Couldn't reach the download server. Check your internet connection. ({e})"))?;

        let resumed = done > 0 && resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        if done > 0 && !resumed {
            log::info!("[download] server did not continue the partial file; starting over");
            hasher = Sha256::new();
            done = 0;
        }
        if !resp.status().is_success() {
            return Err(format!("The download server returned HTTP {}.", resp.status()));
        }

        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&part)
            .await
            .map_err(|e| format!("Couldn't save the model file: {e}"))?;
        let mut last_pct = u8::MAX;
        let mut report = |done: u64| {
            let pct = ((done * 100) / self.size_bytes.max(1)).min(100) as u8;
            if pct != last_pct {
                last_pct = pct;
                on_progress(pct);
            }
        };
        report(done);
        let mut stream = resp.bytes_stream();
        let transfer: Result<(), String> = async {
            loop {
                let next = tokio::time::timeout(STALL_TIMEOUT, stream.next())
                    .await
                    .map_err(|_| "The download stopped receiving data. Try again to continue where it left off.".to_string())?;
                let Some(chunk) = next else { break };
                let chunk = chunk.map_err(|e| format!("The download was interrupted. Try again to continue where it left off. ({e})"))?;
                if done + chunk.len() as u64 > self.size_bytes {
                    return Err(TOO_LARGE.to_string());
                }
                hasher.update(&chunk);
                file.write_all(&chunk)
                    .await
                    .map_err(|e| format!("Couldn't save the model file (is the disk full?): {e}"))?;
                done += chunk.len() as u64;
                report(done);
            }
            file.flush().await.map_err(|e| e.to_string())
        }
        .await;
        drop(file);

        if let Err(e) = transfer {
            if e == TOO_LARGE {
                let _ = tokio::fs::remove_file(&part).await;
            }
            return Err(e);
        }
        let digest = lower_hex(&hasher.finalize());
        if done != self.size_bytes || digest != self.sha256 {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(format!("The downloaded model was damaged (got {done} bytes). Please try again."));
        }
        tokio::fs::rename(&part, dest)
            .await
            .map_err(|e| format!("Couldn't finish saving the model: {e}"))
    }

    /// Hash and length of a usable partial download at `part`; a partial
    /// file that cannot belong to this model is removed.
    async fn resume_point(&self, part: &Path) -> (Sha256, u64) {
        use tokio::io::AsyncReadExt;

        let mut hasher = Sha256::new();
        let len = match tokio::fs::metadata(part).await {
            Ok(m) if m.is_file() && m.len() > 0 && m.len() < self.size_bytes => m.len(),
            Ok(_) => {
                let _ = tokio::fs::remove_file(part).await;
                return (hasher, 0);
            }
            Err(_) => return (hasher, 0),
        };
        let Ok(mut file) = tokio::fs::File::open(part).await else { return (Sha256::new(), 0) };
        let mut buf = vec![0u8; 1 << 20];
        let mut read: u64 = 0;
        while read < len {
            match file.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    hasher.update(&buf[..n]);
                    read += n as u64;
                }
                Err(_) => return (Sha256::new(), 0),
            }
        }
        (hasher, read)
    }
}

const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// No data for this long counts as a stalled download.
#[cfg(not(test))]
const STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
#[cfg(test)]
const STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);
const TOO_LARGE: &str = "The download server sent more data than expected. Please try again.";

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

pub(crate) fn lower_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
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

    /// Serves `body` over HTTP on a local port, honouring `Range: bytes=N-`
    /// when `ranges` is true. After `stall_after` bytes of one response it
    /// stops sending without closing, to simulate a stalled connection.
    fn serve(body: Vec<u8>, ranges: bool, stall_after: Option<usize>) -> String {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut from = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        from = v.trim().trim_end_matches('-').parse().unwrap_or(0);
                    }
                }
                let mut out = stream;
                let (status, start) = if ranges && from > 0 { ("206 Partial Content", from) } else { ("200 OK", 0) };
                let slice = &body[start..];
                let _ = write!(out, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", slice.len());
                match stall_after {
                    Some(n) if n < slice.len() => {
                        let _ = out.write_all(&slice[..n]);
                        let _ = out.flush();
                        std::thread::sleep(std::time::Duration::from_secs(3));
                    }
                    _ => {
                        let _ = out.write_all(slice);
                    }
                }
            }
        });
        format!("http://127.0.0.1:{port}/model.bin")
    }

    fn model_for(body: &[u8], url: String) -> ModelFile {
        ModelFile {
            url: Box::leak(url.into_boxed_str()),
            sha256: Box::leak(super::lower_hex(&Sha256::digest(body)).into_boxed_str()),
            size_bytes: body.len() as u64,
        }
    }

    fn body() -> Vec<u8> {
        (0..200_000u32).map(|i| (i * 7 % 251) as u8).collect()
    }

    #[tokio::test]
    async fn interrupted_download_resumes_and_is_verified() {
        let body = body();
        let model = model_for(&body, serve(body.clone(), true, None));
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("m.bin");
        std::fs::write(part_path(&dest), &body[..70_000]).unwrap();

        let mut first = None;
        model.download(&dest, |p| { first.get_or_insert(p); }).await.unwrap();
        assert_eq!(first, Some(35), "progress starts where the partial file ended");
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert!(!part_path(&dest).exists());
    }

    #[tokio::test]
    async fn server_without_resume_support_starts_over() {
        let body = body();
        let model = model_for(&body, serve(body.clone(), false, None));
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("m.bin");
        std::fs::write(part_path(&dest), &body[..70_000]).unwrap();

        model.download(&dest, |_| {}).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
    }

    #[tokio::test]
    async fn damaged_partial_file_fails_the_checksum_and_is_removed() {
        let body = body();
        let model = model_for(&body, serve(body.clone(), true, None));
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("m.bin");
        std::fs::write(part_path(&dest), vec![0u8; 70_000]).unwrap();

        let err = model.download(&dest, |_| {}).await.unwrap_err();
        assert!(err.contains("damaged"), "{err}");
        assert!(!dest.exists() && !part_path(&dest).exists());
        model.download(&dest, |_| {}).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
    }

    #[tokio::test]
    async fn stalled_download_keeps_progress_for_the_next_try() {
        let body = body();
        let model = model_for(&body, serve(body.clone(), true, Some(50_000)));
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("m.bin");

        let err = model.download(&dest, |_| {}).await.unwrap_err();
        assert!(err.contains("stopped receiving data"), "{err}");
        assert_eq!(std::fs::metadata(part_path(&dest)).unwrap().len(), 50_000);
        assert!(!dest.exists());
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
        assert!(err.contains("Please try again"), "{err}");
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
    }
}
