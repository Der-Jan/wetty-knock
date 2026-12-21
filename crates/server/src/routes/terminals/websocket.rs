//! `GET {base}/ws`: a terminal over a WebSocket.
//!
//! Binary frames carry terminal bytes both ways; text frames carry JSON
//! control messages ([`ClientEvent::control`], [`ServerControl`]). The server
//! pings every `ping_interval` and drops a browser that stays silent for
//! `ping_timeout` past that.

mod clipboard;
pub(crate) use clipboard::start_cleanup;

use std::sync::Arc;

use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code};
use axum::response::Response;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use tokio::time::{Instant, MissedTickBehavior};

use super::{Browser, Delivery, Outgoing, Session, deliver, start};
use crate::models::protocol::{MAX_CONTROL_BYTES, MAX_TERMINAL_INPUT_BYTES};
use crate::models::{ClientEvent, ServerControl};
use crate::services::browser_agent::Agent;
use crate::services::commands::Connection;
use crate::state::AppState;

/// Upgrades the request, then runs a session over the socket.
pub async fn upgrade(
    upgrade: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    Browser(connection): Browser,
) -> Response {
    upgrade
        .max_message_size(MAX_TERMINAL_INPUT_BYTES.max(MAX_CONTROL_BYTES))
        .on_upgrade(move |socket| run(socket, state, connection))
}

/// Why a socket closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// The session finished: the command exited.
    SessionOver,
    /// The browser closed the socket, or the connection broke.
    BrowserGone,
    /// No pong within the ping timeout.
    Silent,
    /// The server is stopping.
    Shutdown,
}

async fn run(mut socket: WebSocket, state: Arc<AppState>, mut connection: Connection) {
    let ssh = state.sessions().ssh();
    let mut agent = if ssh.auth == "browser-key" {
        let Ok(agent) = Agent::bind(ssh.browser_agent_forwarding, ssh.host_helper.is_some()) else {
            tracing::error!("could not create the browser login agent");
            return;
        };
        connection.login_agent = Some(agent.path());
        connection.forward_agent = agent.forward_path();
        Some(agent)
    } else {
        None
    };
    let terminals = state.terminals();
    let (interval, timeout) = (terminals.ping_interval(), terminals.ping_timeout());
    let mut clipboard = clipboard::Clipboard::enable(&mut socket).await;
    let Session { inbox, mut outbox } = start(&state, connection);
    let (mut sink, mut stream) = socket.split();

    let mut ping = tokio::time::interval_at(Instant::now() + interval, interval);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_heard = Instant::now();
    let shutdown = terminals.shutdown().wait();
    tokio::pin!(shutdown);

    let end = loop {
        tokio::select! {
            request = async { agent.as_mut()?.next(ssh).await }, if agent.is_some() => {
                if let Some(text) = request {
                    if sink.send(Message::Text(text.into())).await.is_err() { break End::BrowserGone; }
                } else {
                    agent = None;
                }
            }
            outgoing = outbox.recv() => {
                let Some(outgoing) = outgoing else { break End::SessionOver };
                if sink.send(frame(outgoing)).await.is_err() {
                    break End::BrowserGone;
                }
            }
            message = stream.next() => {
                last_heard = Instant::now();
                let event = match message {
                    Some(Ok(Message::Binary(bytes))) => ClientEvent::input(bytes.into()),
                    Some(Ok(Message::Text(text))) => {
                        if let Some(probe) = &mut clipboard
                            && text.starts_with(r#"{"type":"clipboard-image","#)
                        {
                            if let Some(reply) = probe.receive(&text).await
                                && sink.send(Message::Text(reply.into())).await.is_err()
                            {
                                break End::BrowserGone;
                            }
                            continue;
                        }
                        let event = ClientEvent::control(text.as_bytes());
                        if event.is_none() && let Some(agent) = &mut agent {
                            agent.answer(&text);
                            continue;
                        }
                        event
                    },
                    // axum answers pings itself; any frame shows the browser is there.
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break End::BrowserGone,
                };
                match deliver(&inbox, event) {
                    Delivery::Ended => break End::SessionOver,
                    Delivery::Invalid => tracing::debug!("ignoring an invalid message"),
                    Delivery::Queued | Delivery::Busy => {}
                }
            }
            _ = ping.tick() => {
                if let Some(uploads) = &mut clipboard {
                    uploads.expire(std::time::Instant::now());
                }
                if last_heard.elapsed() > interval + timeout {
                    break End::Silent;
                }
                if sink.send(Message::Ping(Bytes::new())).await.is_err() {
                    break End::BrowserGone;
                }
            }
            () = &mut shutdown => break End::Shutdown,
        }
    };

    tracing::info!(?end, "websocket closed");
    // Dropping the inbox ends the session, if it hasn't ended already.
    drop(inbox);
    let close = match end {
        End::SessionOver => Some((close_code::NORMAL, "session over")),
        End::Shutdown => Some((close_code::AWAY, "server shutting down")),
        End::Silent => Some((close_code::POLICY, "no pong within the ping timeout")),
        End::BrowserGone => None,
    };
    if let Some((code, reason)) = close {
        let frame = CloseFrame {
            code,
            reason: reason.into(),
        };
        let _ = sink.send(Message::Close(Some(frame))).await;
    }
}

/// What a session sends, as a WebSocket frame.
fn frame(outgoing: Outgoing) -> Message {
    match outgoing {
        Outgoing::Data(text) => Message::Binary(Bytes::from(text)),
        Outgoing::Login => Message::Text(ServerControl::Login.json().into()),
        Outgoing::Logout => Message::Text(ServerControl::Logout.json().into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_binary_and_control_is_text() {
        assert_eq!(
            frame(Outgoing::Data("hi".into())),
            Message::Binary(Bytes::from_static(b"hi"))
        );
        assert_eq!(
            frame(Outgoing::Login),
            Message::Text(r#"{"type":"login"}"#.into())
        );
    }
}
