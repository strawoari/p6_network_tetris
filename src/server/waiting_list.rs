use std::collections::VecDeque;
use std::fmt;

use crate::server::client_conn::{ClientConn, ClientConnStatus};
use crate::server::game_match::GameMatch;

//FIFO
/// Queue of connections waiting for an opponent. Holds server-side `ClientConn` handles.
pub struct WaitingList(VecDeque<ClientConn>);

impl WaitingList {
    pub fn new() -> Self {
        Self(VecDeque::new())
    }

    // fn push(&mut self, client: ClientConn) {
    //     self.0.push_back(client);
    // }

    // fn remove(&mut self, index: usize) -> Option<ClientConn> {
    //     self.0.remove(index)
    // }

    // Queues conn at the back and marks it Queued.
    // Returns conn back if a client with the same username is already waiting.
    pub fn push(&mut self, mut conn: ClientConn) -> Result<(), ClientConn> {
        if self.is_queued(conn.username()) {
            return Err(conn);
        }
        conn.mark_queued();
        self.0.push_back(conn);
        Ok(())
    }

    // Removes the waiting client with `username`, e.g. on disconnect.
    pub fn remove(&mut self, username: &str) -> Option<ClientConn> {
        let index = self.0.iter().position(|conn| conn.username() == username)?;
        self.0.remove(index)
    }

    pub fn is_queued(&self, username: &str) -> bool {
        self.0.iter().any(|conn| conn.username() == username)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Pairs the two longest-waiting queued connections and returns them with seed.
    /// Return None if fewer than two clients can be paired.
    pub fn try_pair(&mut self, seed: [u8; 16]) -> Option<GameMatch> {
        let (i, j) = first_pending_pair(self.0.len(), |index| {
            self.0
                .get(index)
                .is_some_and(|conn| conn.status() == ClientConnStatus::Queued)
        })?;

        let mut p2 = self.0.remove(j)?;
        let mut p1 = self.0.remove(i)?;

        // Both clients leave the queue.
        p1.mark_in_game();
        p2.mark_in_game();

        Some(GameMatch::new(p1, p2, seed))
    }
}

/// Indices of the first two entries that can be paired, in queue order.
pub fn first_pending_pair(len: usize, is_pending: impl Fn(usize) -> bool) -> Option<(usize, usize)> {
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

impl Default for WaitingList {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for WaitingList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|conn| (conn.username(), conn.status())))
            .finish()
    }
}
