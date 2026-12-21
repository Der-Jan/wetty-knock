//! Opt-in clipboard probe. Images stay in the container.

use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use axum::extract::ws::{Message, WebSocket};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use tokio::sync::{Semaphore, SemaphorePermit};

const LIMIT: usize = 5 * 1024 * 1024;
static SLOTS: Semaphore = Semaphore::const_new(4);

#[derive(Deserialize)]
struct Chunk<'a> {
    offset: usize,
    total: usize,
    data: &'a str,
}

struct Image(PathBuf);

impl Image {
    fn save(data: &[u8]) -> io::Result<Self> {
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
        let path = PathBuf::from(format!("/tmp/wetty-clipboard-{id:032x}.{extension}"));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let image = Self(path);
        file.write_all(data)?;
        Ok(image)
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[derive(Default)]
pub(super) struct Clipboard {
    buffer: Vec<u8>,
    total: usize,
    saved: Option<Image>,
    slot: Option<SemaphorePermit<'static>>,
}

impl Clipboard {
    pub(super) async fn enable(socket: &mut WebSocket) -> Option<Self> {
        if std::env::var("WETTY_CLIPBOARD_TEST").as_deref() != Ok("1") {
            return None;
        }
        socket
            .send(Message::Text(r#"{"type":"clipboard-ready"}"#.into()))
            .await
            .ok()?;
        Some(Self::default())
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
        if complete == Some(true)
            && let Ok(Ok(image)) = tokio::task::spawn_blocking(move || Image::save(&data)).await
        {
            let response = serde_json::json!({"type":"clipboard-saved","path":image.0,"size":size});
            self.saved = Some(image);
            return Some(response.to_string());
        }
        if self.saved.is_none() {
            self.slot = None;
        }
        Some(r#"{"type":"clipboard-error"}"#.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn frame(offset: usize, total: usize, bytes: &[u8]) -> String {
        serde_json::json!({"type":"clipboard-image","offset":offset,"total":total,"data":STANDARD.encode(bytes)}).to_string()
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
        assert!(clipboard.saved.is_none());
        let reply = clipboard
            .receive(&frame(8, data.len(), &data[8..]))
            .await
            .expect("receipt");
        let path = clipboard.saved.as_ref().expect("file").0.clone();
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
        let replacement = clipboard.saved.as_ref().expect("file").0.clone();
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
            assert!(clipboard.saved.is_none());
        }
    }
}
