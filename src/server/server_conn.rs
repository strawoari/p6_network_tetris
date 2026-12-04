use std::fmt;

use axum::extract::ws::{Message, WebSocket};
use futures_util::{StreamExt, stream::{SplitSink, SplitStream}};
use tokio::sync::mpsc::UnboundedSender;

use crate::server::protocol::ProtocolError;

/// Remote client status on server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientConnStatus {
    Idle,
    Queued,
    InGame,
}

/// Server-side handle to one connected client.
/// write line into `out` to talk to the bot.
pub struct ServerConn {
    username: String,
    status: ClientConnStatus,
    tx: UnboundedSender<String>,
    rx: SplitStream<WebSocket>,
}

impl ServerConn {
    pub fn new(username: impl Into<String>, tx: UnboundedSender<String>, rx: SplitStream<WebSocket>) -> Self {
        Self {
            username: username.into(),
            status: ClientConnStatus::Idle,
            tx,
            rx,
        }
    }

    pub fn send(&self, msg: &str) -> Result<(), ProtocolError> {
        if self.tx.send(msg.to_owned()).is_err() {
            Err(ProtocolError::ServerSendingMsgError)
        } else {
            Ok(())
        }
    }

    pub async fn recv(&mut self) -> Result<String, ProtocolError> {
        let Some(msg) = self.rx.next().await else {
            return Err(ProtocolError::ServerReceivingMsgError);
        };

        match msg {
            Ok(Message::Text(msg)) => Ok(msg.to_string()),
            _ => Err(ProtocolError::ServerReceivingMsgError)
        }
    }

    /// Game over and give back rx
    pub fn close(self) -> SplitStream<WebSocket> {
        self.rx
    }

    pub fn username(&self) -> &str {
        &self.username
    }

    pub fn status(&self) -> ClientConnStatus {
        self.status
    }

    /// Moves this client into the matchmaking queue.
    pub(crate) fn mark_queued(&mut self) {
        self.status = ClientConnStatus::Queued;
    }

    /// Moves this client into a game.
    pub(crate) fn mark_in_game(&mut self) {
        self.status = ClientConnStatus::InGame;
    }

    /// Queues line for the socket that owns this client.
    /// Returns false if socket is gone i.e. the client disconnected.
    pub fn send_line(&self, line: impl Into<String>) -> bool {
        self.tx.send(line.into()).is_ok()
    }
}

impl fmt::Debug for ServerConn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientConn")
            .field("username", &self.username)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}
