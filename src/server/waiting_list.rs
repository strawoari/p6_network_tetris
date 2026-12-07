use std::collections::VecDeque;
use std::fmt;

use crate::server::game_match::GameMatch;
use crate::server::protocol::{NonBlockingReceiver, NonBlockingSender};
use crate::server::server::ServerConfig;
use crate::server::server_conn::{ClientConnStatus, ServerConn};

//FIFO
/// Queue of connections waiting for an opponent. Holds server-side `ClientConn` handles.
pub struct WaitingList<S, R>
where
    S: NonBlockingSender,
    R: NonBlockingReceiver,
{
    wait_list: VecDeque<ServerConn<S, R>>,
}

impl<S, R> WaitingList<S, R>
where
    S: NonBlockingSender,
    R: NonBlockingReceiver,
{
    pub fn new() -> Self {
        Self {
            wait_list: VecDeque::new(),
        }
    }

    // Queues conn at the back and marks it Queued.
    // Returns error if a client with the same username is already waiting.
    pub fn add(&mut self, mut conn: ServerConn<S, R>) -> Result<(), ServerConn<S, R>> {
        if self.is_queued(conn.username()) {
            return Err(conn);
        }
        conn.mark_queued();
        self.wait_list.push_back(conn);
        Ok(())
    }

    // Removes the waiting client with `username`, e.g. on disconnect.
    pub fn remove(&mut self, username: &str) -> Option<ServerConn<S, R>> {
        let index = self
            .wait_list
            .iter()
            .position(|conn| conn.username() == username)?;
        self.wait_list.remove(index)
    }

    pub fn is_queued(&self, username: &str) -> bool {
        self.wait_list
            .iter()
            .any(|conn| conn.username() == username)
    }

    pub fn len(&self) -> usize {
        self.wait_list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.wait_list.is_empty()
    }

    /// Pairs the two longest-waiting queued connections and returns them with seed.
    /// Return None if fewer than two clients can be paired.
    pub fn try_pair(&mut self, config: &ServerConfig) -> Option<GameMatch<S, R>> {
        let (i, j) = first_pending_pair(self.wait_list.len(), |index| {
            self.wait_list
                .get(index)
                .is_some_and(|conn| conn.status() == ClientConnStatus::Queued)
        })?;

        let mut p2 = self.wait_list.remove(j)?;
        let mut p1 = self.wait_list.remove(i)?;

        // Both clients leave the queue.
        p1.mark_in_game();
        p2.mark_in_game();

        Some(GameMatch::new(p1, p2, config))
    }
}

/// Indices of the first two entries that can be paired, in queue order.
pub fn first_pending_pair(
    len: usize,
    is_pending: impl Fn(usize) -> bool,
) -> Option<(usize, usize)> {
    let mut first = None;
    for index in 0..len {
        if !is_pending(index) {
            continue;
        }
        match first {
            None => first = Some(index),
            Some(first) => return Some((first, index)),
        }
    }
    None
}

impl<S, R> Default for WaitingList<S, R>
where
    S: NonBlockingSender,
    R: NonBlockingReceiver,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<S, R> fmt::Debug for WaitingList<S, R>
where
    S: NonBlockingSender,
    R: NonBlockingReceiver,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(
                self.wait_list
                    .iter()
                    .map(|conn| (conn.username(), conn.status())),
            )
            .finish()
    }
}
