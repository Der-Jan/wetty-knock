//! Private OpenSSH login and optional forwarding sockets for one WebSocket.
use std::collections::HashMap;
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;

use crate::config::SshConfig;

const FAILURE: &[u8] = &[5];
const LIST: u8 = 11;
const SIGN: u8 = 13;
const ADD_IDENTITY: u8 = 17;
const EXTENSION: u8 = 27;
const LOGIN: u32 = 0;

struct Directory(PathBuf);
impl Directory {
    fn listen(&self, name: &str) -> io::Result<UnixListener> {
        let path = self.0.join(name);
        let listener = UnixListener::bind(&path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        for name in ["agent", "forward"] {
            let _ = std::fs::remove_file(self.0.join(name));
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}

enum Request {
    Packet(u32, Vec<u8>, oneshot::Sender<Vec<u8>>),
    Closed(u32),
}

struct Pending {
    id: u64,
    expected: u8,
    reply: oneshot::Sender<Vec<u8>>,
}

pub(crate) struct Agent {
    directory: Directory,
    forward_path: Option<String>,
    // Dropping the set cancels listeners and their connected clients.
    _tasks: JoinSet<()>,
    requests: mpsc::Receiver<Request>,
    pending: HashMap<u32, Pending>,
    sequence: u64,
}

impl Agent {
    pub fn bind(forwarding: bool) -> io::Result<Self> {
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| io::Error::other("agent randomness"))?;
        let id = u128::from_be_bytes(random);
        let path = PathBuf::from(format!("/tmp/wetty-{id:032x}"));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        let directory = Directory(path);
        let listener = directory.listen("agent")?;
        let (sender, requests) = mpsc::channel(8);
        let mut tasks = JoinSet::new();
        let forward_path = if forwarding {
            let forward = directory.listen("forward")?;
            tasks.spawn(accept_forwarded(forward, sender.clone()));
            Some(directory.0.join("forward").display().to_string())
        } else {
            None
        };
        tasks.spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let _ = serve(&mut stream, &sender, LOGIN).await;
                // OpenSSH probes IdentityAgent again before enabling ForwardAgent.
                // Keep accepting those probes without offering another login.
                if forwarding {
                    while listener.accept().await.is_ok() {}
                }
            }
        });
        Ok(Self {
            directory,
            forward_path,
            _tasks: tasks,
            requests,
            pending: HashMap::new(),
            sequence: 0,
        })
    }

    pub fn path(&self) -> String {
        self.directory.0.join("agent").display().to_string()
    }

    pub fn forward_path(&self) -> Option<String> {
        self.forward_path.clone()
    }

    pub async fn next(&mut self, ssh: &SshConfig) -> Option<String> {
        let (connection, mut packet, reply) = match self.requests.recv().await? {
            Request::Closed(connection) => {
                self.pending.remove(&connection);
                return Some(
                    serde_json::json!({"type":"ssh-forward-close","connection": connection})
                        .to_string(),
                );
            }
            Request::Packet(connection, packet, reply) => (connection, packet, reply),
        };
        self.sequence += 1;
        let expected = if matches!(packet[0], EXTENSION | ADD_IDENTITY) {
            6
        } else {
            packet[0] + 1
        };
        self.pending.insert(
            connection,
            Pending {
                id: self.sequence,
                expected,
                reply,
            },
        );
        let encoded = STANDARD.encode(&packet);
        packet.fill(0);
        Some(
            serde_json::json!({
                "type": if connection == LOGIN { "ssh-login" } else { "ssh-forward" },
                "connection": connection, "id": self.sequence,
                "user": ssh.user, "host": ssh.host, "port": ssh.port,
                "packet": encoded
            })
            .to_string(),
        )
    }

    pub fn answer(&mut self, text: &str) {
        #[derive(Deserialize)]
        struct Answer {
            #[serde(rename = "type")]
            kind: String,
            connection: u32,
            id: u64,
            packet: String,
        }
        // Up to eight imported RSA-8192 keys, comments and the generated key.
        if text.len() > 24576 {
            return;
        }
        let Ok(answer) = serde_json::from_str::<Answer>(text) else {
            return;
        };
        let channel = if answer.connection == LOGIN {
            "ssh-login"
        } else {
            "ssh-forward"
        };
        if answer.kind != channel {
            return;
        }
        if self
            .pending
            .get(&answer.connection)
            .is_none_or(|p| p.id != answer.id)
        {
            return;
        }
        let Some(pending) = self.pending.remove(&answer.connection) else {
            return;
        };
        if let Ok(packet) = STANDARD.decode(answer.packet)
            && (packet == FAILURE
                || (packet.first() == Some(&pending.expected)
                    && match pending.expected {
                        6 => packet.len() == 1,
                        12 => packet.len() <= 16384,
                        _ => packet.len() <= 2048,
                    }))
        {
            let _ = pending.reply.send(packet);
        }
    }
}

async fn accept_forwarded(listener: UnixListener, sender: mpsc::Sender<Request>) {
    let mut clients = JoinSet::new();
    let mut connection = LOGIN;
    loop {
        tokio::select! {
            _ = clients.join_next(), if !clients.is_empty() => {}
            accepted = listener.accept() => {
                let Ok((mut stream, _)) = accepted else { return; };
                if clients.len() >= 4 { continue; }
                connection += 1;
                let sender = sender.clone();
                clients.spawn(async move {
                    let _ = serve(&mut stream, &sender, connection).await;
                    let _ = sender.send(Request::Closed(connection)).await;
                });
            }
        }
    }
}

async fn serve(
    stream: &mut UnixStream,
    sender: &mpsc::Sender<Request>,
    connection: u32,
) -> io::Result<()> {
    let forwarded = connection != LOGIN;
    let mut listed = false;
    loop {
        let len = stream.read_u32().await?;
        if !(1..=65536).contains(&len) {
            return Ok(());
        }
        let mut packet = vec![0; len as usize];
        stream.read_exact(&mut packet).await?;
        let kind = packet[0];
        let response = if (packet == [LIST] && (!listed || forwarded))
            || (kind == SIGN && listed)
            || (forwarded && matches!(kind, EXTENSION | ADD_IDENTITY) && len <= 16384)
        {
            listed |= kind == LIST;
            let (reply, result) = oneshot::channel();
            if sender
                .send(Request::Packet(connection, packet, reply))
                .await
                .is_err()
            {
                return Ok(());
            }
            // OpenSSH sends one request at a time. Cancel approval immediately on EOF.
            let mut extra = [0];
            tokio::select! {
                _ = stream.read(&mut extra) => return Ok(()),
                () = tokio::time::sleep(Duration::from_secs(55)) => return Ok(()),
                result = result => result.unwrap_or_else(|_| FAILURE.to_vec()),
            }
        } else {
            FAILURE.to_vec()
        };
        stream
            .write_u32(u32::try_from(response.len()).map_err(io::Error::other)?)
            .await?;
        stream.write_all(&response).await?;
        if !forwarded && kind == SIGN {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn forwarding_is_opt_in_and_sockets_are_removed_on_disconnect() {
        assert!(Agent::bind(false).unwrap().forward_path().is_none());
        let agent = Agent::bind(true).unwrap();
        let login = PathBuf::from(agent.path());
        let forward = PathBuf::from(agent.forward_path().unwrap());
        assert_ne!(login, forward);
        assert!(login.exists() && forward.exists());
        drop(agent);
        assert!(!login.exists() && !forward.exists());
    }

    #[tokio::test]
    async fn only_forwarding_can_request_an_import() {
        let mut agent = Agent::bind(true).unwrap();
        let mut login = UnixStream::connect(agent.path()).await.unwrap();
        let mut forward = UnixStream::connect(agent.forward_path().unwrap())
            .await
            .unwrap();
        let add = [0, 0, 0, 1, ADD_IDENTITY];
        login.write_all(&add).await.unwrap();
        assert_eq!(login.read_u32().await.unwrap(), 1);
        assert_eq!(login.read_u8().await.unwrap(), 5);
        forward.write_all(&add).await.unwrap();
        let Some(Request::Packet(id, packet, reply)) = agent.requests.recv().await else {
            panic!("missing import request")
        };
        assert_ne!(id, LOGIN);
        assert_eq!(packet, [ADD_IDENTITY]);
        reply.send(vec![6]).unwrap();
        assert_eq!(forward.read_u32().await.unwrap(), 1);
        assert_eq!(forward.read_u8().await.unwrap(), 6);
    }

    #[tokio::test]
    async fn forwarding_rejects_constrained_imports_and_cancels_pending_requests_on_eof() {
        let mut agent = Agent::bind(true).unwrap();
        let mut stream = UnixStream::connect(agent.forward_path().unwrap())
            .await
            .unwrap();
        stream.write_all(&[0, 0, 0, 1, 25]).await.unwrap();
        assert_eq!(stream.read_u32().await.unwrap(), 1);
        assert_eq!(stream.read_u8().await.unwrap(), 5);
        stream.write_all(&[0, 0, 0, 1, LIST]).await.unwrap();
        let Some(Request::Packet(id, packet, reply)) = agent.requests.recv().await else {
            panic!("missing list request")
        };
        assert_ne!(id, LOGIN);
        assert_eq!(packet, [LIST]);
        drop(stream);
        let closed = tokio::time::timeout(Duration::from_secs(2), agent.requests.recv())
            .await
            .unwrap();
        assert!(matches!(closed,Some(Request::Closed(n)) if n == id));
        assert!(reply.is_closed());
    }
}
