use std::fmt;

use crate::server::protocol::{NonBlockingReceiver, NonBlockingSender, ProtocolError};

/// Remote client status on server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientConnStatus {
    Idle,
    Queued,
    InGame,
}

/// Server-side handle to one connected client.
/// write line into `out` to talk to the bot.
pub struct ServerConn <S, R>
    where S: NonBlockingSender, R: NonBlockingReceiver {
    username: String,
    status: ClientConnStatus,
    tx: S,
    rx: R,
}

impl <S, R> ServerConn <S, R>
    where S: NonBlockingSender, R: NonBlockingReceiver {
    pub fn new(
        username: impl Into<String>,
        tx: S,
        rx: R,
    ) -> Self {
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

    pub fn recv(&mut self) -> Result<Option<String>, ProtocolError> {
        self.rx.try_recv()
    }

    /// Game over and give back rx
    pub fn close(self) -> R {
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

impl <S, R> fmt::Debug for ServerConn<S, R>
    where S: NonBlockingSender, R: NonBlockingReceiver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientConn")
            .field("username", &self.username)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}
