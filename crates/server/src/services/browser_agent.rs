//! A single-use OpenSSH login agent tied to one WebSocket.
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::config::SshConfig;

const FAILURE: &[u8] = &[5];
const LIST: u8 = 11;
const SIGN: u8 = 13;

struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("agent"));
        let _ = std::fs::remove_dir(&self.0);
    }
}

struct Request {
    packet: Vec<u8>,
    reply: oneshot::Sender<Vec<u8>>,
}

pub(crate) struct Agent {
    directory: Directory,
    task: JoinHandle<()>,
    requests: mpsc::Receiver<Request>,
    pending: Option<(u8, oneshot::Sender<Vec<u8>>)>,
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Agent {
    pub fn bind() -> io::Result<Self> {
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| io::Error::other("agent randomness"))?;
        let id = u128::from_be_bytes(random);
        let path = PathBuf::from(format!("/tmp/wetty-{id:032x}"));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        let directory = Directory(path);
        let socket = directory.0.join("agent");
        let listener = UnixListener::bind(&socket)?;
        std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
        let (sender, requests) = mpsc::channel(1);
        let task = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let _ = serve(&mut stream, sender).await;
            }
        });
        Ok(Self {
            directory,
            task,
            requests,
            pending: None,
        })
    }

    pub fn path(&self) -> String {
        self.directory.0.join("agent").display().to_string()
    }

    pub async fn next(&mut self, ssh: &SshConfig) -> Option<String> {
        let request = self.requests.recv().await?;
        let kind = request.packet[0];
        self.pending = Some((kind, request.reply));
        Some(
            serde_json::json!({
                "type": "ssh-login",
                "user": ssh.user,
                "host": ssh.host,
                "port": ssh.port,
                "packet": STANDARD.encode(request.packet)
            })
            .to_string(),
        )
    }

    pub fn answer(&mut self, text: &str) {
        #[derive(Deserialize)]
        struct Answer {
            #[serde(rename = "type")]
            kind: String,
            packet: String,
        }
        if text.len() > 2048 {
            return;
        }
        let Ok(answer) = serde_json::from_str::<Answer>(text) else {
            return;
        };
        if answer.kind != "ssh-login" {
            return;
        }
        let Ok(packet) = STANDARD.decode(answer.packet) else {
            return;
        };
        if let Some((kind, reply)) = self.pending.take() {
            if packet == FAILURE || packet.first() == Some(&(kind + 1)) {
                let _ = reply.send(packet);
            }
        }
    }
}

async fn serve(stream: &mut UnixStream, sender: mpsc::Sender<Request>) -> io::Result<()> {
    let mut listed = false;
    loop {
        let len = stream.read_u32().await?;
        if !(1..=65536).contains(&len) {
            return Ok(());
        }
        let mut packet = vec![0; len as usize];
        stream.read_exact(&mut packet).await?;
        let kind = packet[0];
        let response = if (packet == [LIST] && !listed) || (kind == SIGN && listed) {
            listed = true;
            let (reply, result) = oneshot::channel();
            if sender.send(Request { packet, reply }).await.is_err() {
                return Ok(());
            }
            tokio::time::timeout(Duration::from_secs(55), result)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_else(|| FAILURE.to_vec())
        } else {
            // Decline extensions and every operation outside login.
            FAILURE.to_vec()
        };
        stream
            .write_u32(u32::try_from(response.len()).map_err(io::Error::other)?)
            .await?;
        stream.write_all(&response).await?;
        if kind == SIGN {
            return Ok(());
        }
    }
}
