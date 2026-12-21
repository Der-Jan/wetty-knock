//! WebSocket clipboard images for a bind-mounted directory or the container-only probe.

use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use tokio::sync::{Semaphore, SemaphorePermit};

mod cleanup;

pub(crate) use cleanup::start_cleanup;

const RETENTION: Duration = Duration::from_secs(24 * 60 * 60);
const MOUNT: &str = "/uploads";
const SESSION_FILES: usize = 100;
const SESSION_LIMIT: usize = 50 * 1024 * 1024;
const LIMIT: usize = 5 * 1024 * 1024;
static SLOTS: Semaphore = Semaphore::const_new(4);

#[derive(Deserialize)]
struct Chunk<'a> {
    offset: usize,
    total: usize,
    data: &'a str,
}

struct Image {
    path: PathBuf,
    saved_at: Instant,
    size: usize,
}

impl Image {
    fn save(data: &[u8], directory: &Path, mode: u32) -> io::Result<Self> {
        let extension = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "png"
        } else if data.starts_with(b"\xff\xd8\xff") {
            "jpg"
        } else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| io::ErrorKind::Other)?;
        let id = u128::from_be_bytes(random);
        let path = directory.join(format!("wetty-clipboard-{id:032x}.{extension}"));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&path)?;
        let image = Self {
            path,
            saved_at: Instant::now(),
            size: data.len(),
        };
        file.write_all(data)?;
        Ok(image)
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[derive(Default)]
pub(super) struct Clipboard {
    buffer: Vec<u8>,
    total: usize,
    host_path: Option<PathBuf>,
    saved: Vec<Image>,
    saved_bytes: usize,
    slot: Option<SemaphorePermit<'static>>,
}

fn valid_host_path(path: &Path) -> bool {
    path.is_absolute()
        && path.components().any(|c| matches!(c, Component::Normal(_)))
        && !path.components().any(|c| c == Component::ParentDir)
        && !path
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .any(u8::is_ascii_control)
}

fn configured_host_path() -> Option<PathBuf> {
    std::env::var("WETTY_UPLOAD_HOST_PATH")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

impl Clipboard {
    pub(super) fn expire(&mut self, now: Instant) {
        self.saved.retain(|image| {
            if now.duration_since(image.saved_at) < RETENTION {
                return true;
            }
            self.saved_bytes = self.saved_bytes.saturating_sub(image.size);
            false
        });
        if self.saved.is_empty() && self.buffer.is_empty() {
            self.slot = None;
        }
    }

    pub(super) async fn enable(socket: &mut WebSocket) -> Option<Self> {
        let host_path = configured_host_path();
        if let Some(path) = &host_path {
            if !valid_host_path(path) || !Path::new(MOUNT).is_dir() {
                tracing::warn!(
                    "image uploads require an absolute host path and a directory mounted at /uploads"
                );
                return None;
            }
        } else if std::env::var("WETTY_CLIPBOARD_TEST").as_deref() != Ok("1") {
            return None;
        }
        socket
            .send(Message::Text(r#"{"type":"clipboard-ready"}"#.into()))
            .await
            .ok()?;
        Some(Self {
            host_path,
            ..Self::default()
        })
    }

    fn append(&mut self, chunk: &Chunk<'_>) -> Option<bool> {
        if chunk.total == 0 || chunk.total > LIMIT || chunk.data.is_empty() {
            return None;
        }
        if chunk.offset == 0 {
            self.buffer.clear();
            self.total = chunk.total;
            if self.slot.is_none() {
                self.slot = Some(SLOTS.try_acquire().ok()?);
            }
        }
        if chunk.offset != self.buffer.len() || chunk.total != self.total {
            return None;
        }
        let bytes = STANDARD.decode(chunk.data).ok()?;
        if self.buffer.len() + bytes.len() > self.total {
            return None;
        }
        self.buffer.extend_from_slice(&bytes);
        Some(self.buffer.len() == self.total)
    }

    pub(super) async fn receive(&mut self, text: &str) -> Option<String> {
        let complete = serde_json::from_str(text)
            .ok()
            .and_then(|chunk| self.append(&chunk));
        if complete == Some(false) {
            return None;
        }
        let data = std::mem::take(&mut self.buffer);
        self.total = 0;
        let size = data.len();
        if self.host_path.is_some()
            && (self.saved_bytes + size > SESSION_LIMIT || self.saved.len() >= SESSION_FILES)
        {
            return Some(r#"{"type":"clipboard-full"}"#.into());
        }
        let (directory, mode) = if self.host_path.is_some() {
            (MOUNT, 0o640)
        } else {
            ("/tmp", 0o600)
        };
        if complete == Some(true)
            && let Ok(Ok(image)) =
                tokio::task::spawn_blocking(move || Image::save(&data, Path::new(directory), mode))
                    .await
        {
            return Some(self.receipt(image));
        }
        if self.saved.is_empty() {
            self.slot = None;
        }
        Some(r#"{"type":"clipboard-error"}"#.into())
    }

    fn receipt(&mut self, image: Image) -> String {
        let size = image.size;
        let response = if let Some(host_path) = &self.host_path {
            let filename = image.path.file_name().expect("generated image filename");
            self.saved_bytes += size;
            serde_json::json!({"type":"clipboard-uploaded","path":host_path.join(filename),"size":size})
        } else {
            self.saved.clear();
            serde_json::json!({"type":"clipboard-saved","path":image.path,"size":size})
        };
        self.saved.push(image);
        response.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn frame(offset: usize, total: usize, bytes: &[u8]) -> String {
        serde_json::json!({"type":"clipboard-image","offset":offset,"total":total,"data":STANDARD.encode(bytes)}).to_string()
    }

    #[test]
    fn host_paths_must_be_absolute_and_safe_for_the_terminal() {
        for invalid in ["", "/", "../files", "/tmp/../home", "/tmp/\n", "/tmp/\x1b"] {
            assert!(!valid_host_path(Path::new(invalid)));
        }
        assert!(valid_host_path(Path::new("/home/test/my uploads/")));
    }

    #[test]
    fn receipts_use_the_host_path_and_retain_multiple_images_until_disconnect() {
        let mut clipboard = Clipboard {
            host_path: Some("/home/test/images/".into()),
            ..Clipboard::default()
        };
        let mut paths = Vec::new();
        for _ in 0..2 {
            let image = Image::save(b"\xff\xd8\xff", Path::new("/tmp"), 0o600).expect("image");
            let local = image.path.clone();
            let reply: serde_json::Value =
                serde_json::from_str(&clipboard.receipt(image)).expect("receipt");
            assert_eq!(reply["type"], "clipboard-uploaded");
            assert_eq!(
                Path::new(reply["path"].as_str().expect("path")),
                Path::new("/home/test/images").join(local.file_name().expect("name"))
            );
            paths.push(local);
        }
        assert!(paths.iter().all(|p| p.exists()));
        drop(clipboard);
        assert!(paths.iter().all(|p| !p.exists()));
    }

    #[test]
    fn open_session_expires_only_old_images_and_reclaims_quota() {
        let mut clipboard = Clipboard {
            host_path: Some("/home/test/images".into()),
            slot: Some(SLOTS.try_acquire().expect("slot")),
            ..Clipboard::default()
        };
        let old = Image::save(b"\xff\xd8\xff", Path::new("/tmp"), 0o600).expect("image");
        let later = old.saved_at + Duration::from_secs(30);
        let mut recent = Image::save(b"\xff\xd8\xff", Path::new("/tmp"), 0o600).expect("image");
        recent.saved_at = later;
        let old_path = old.path.clone();
        let recent_path = recent.path.clone();
        let expiry = old.saved_at + RETENTION;
        clipboard.receipt(old);
        clipboard.receipt(recent);
        clipboard.expire(expiry);
        assert!(!old_path.exists());
        assert!(recent_path.exists());
        assert_eq!(clipboard.saved_bytes, 3);
        assert!(clipboard.slot.is_some());
        clipboard.expire(later + RETENTION);
        assert!(!recent_path.exists());
        assert_eq!(clipboard.saved_bytes, 0);
        assert!(clipboard.slot.is_none());
    }

    #[tokio::test]
    async fn full_session_refuses_more_images() {
        let mut clipboard = Clipboard {
            host_path: Some("/home/test/images".into()),
            saved_bytes: SESSION_LIMIT,
            ..Clipboard::default()
        };
        let reply = clipboard
            .receive(&frame(0, 3, b"\xff\xd8\xff"))
            .await
            .expect("quota error");
        assert!(reply.contains("clipboard-full"));
        assert!(clipboard.saved.is_empty());
    }

    #[tokio::test]
    async fn private_image_is_replaced_then_removed_on_disconnect() {
        let mut clipboard = Clipboard::default();
        let data = b"\x89PNG\r\n\x1a\nexample";
        assert!(
            clipboard
                .receive(&frame(0, data.len(), &data[..8]))
                .await
                .is_none()
        );
        assert!(clipboard.saved.is_empty());
        let reply = clipboard
            .receive(&frame(8, data.len(), &data[8..]))
            .await
            .expect("receipt");
        let path = clipboard.saved.last().expect("file").path.clone();
        assert!(reply.contains("clipboard-saved"));
        assert_eq!(std::fs::read(&path).expect("read"), data);
        assert_eq!(
            path.metadata().expect("metadata").permissions().mode() & 0o777,
            0o600
        );
        clipboard
            .receive(&frame(0, 3, b"\xff\xd8\xff"))
            .await
            .expect("receipt");
        assert!(!path.exists());
        let replacement = clipboard.saved.last().expect("file").path.clone();
        drop(clipboard);
        assert!(!replacement.exists());
    }

    #[tokio::test]
    async fn rejects_invalid_images_and_out_of_sequence_chunks() {
        let mut clipboard = Clipboard::default();
        for bad in [
            frame(0, 3, b"abc"),
            frame(0, LIMIT + 1, b"x"),
            frame(1, 2, b"x"),
            frame(0, 1, b"xy"),
        ] {
            assert!(
                clipboard
                    .receive(&bad)
                    .await
                    .expect("error")
                    .contains("clipboard-error")
            );
            assert!(clipboard.saved.is_empty());
        }
    }
}
