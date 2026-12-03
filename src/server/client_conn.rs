use std::fmt;

use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

/// Remote client status on server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientConnStatus {
    Idle,
    Queued,
    InGame,
}

/// Server-side handle to one connected client.
/// write line into `out` to talk to the bot.
pub struct ClientConn {
    username: String,
    status: ClientConnStatus,
    tx: UnboundedSender<String>,
    rx: UnboundedReceiver<String>,
}

impl ClientConn {
    pub fn new(username: impl Into<String>, tx: UnboundedSender<String>, rx: UnboundedReceiver<String>) -> Self {
        Self {
            username: username.into(),
            status: ClientConnStatus::Idle,
            tx,
            rx,
        }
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

impl fmt::Debug for ClientConn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientConn")
            .field("username", &self.username)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}
