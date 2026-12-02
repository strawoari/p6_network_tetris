use std::collections::VecDeque;
use std::fmt;

use crate::client::client::{Client, ClientStatus};

pub struct Match {
    pub p0: Client,
    pub p1: Client,
    pub seed: [u8; 16],
}

//FIFO
pub struct MatchmakingQueue(VecDeque<Client>);

impl MatchmakingQueue {
    pub fn new() -> Self {
        Self(VecDeque::new())
    }

    pub fn push(&mut self, client: Client) {
        self.0.push_back(client);
    }

    pub fn remove(&mut self, index: usize) -> Option<Client> {
        self.0.remove(index)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Pairs the two longest-waiting still-pending clients and returns them with `seed`.
    /// Return None if fewer than two clients can be paired.
    pub fn try_pair(&mut self, seed: [u8; 16]) -> Option<Match> {
        let (i, j) = first_pending_pair(self.0.len(), |index| {
            self.0
                .get(index)
                .is_some_and(|client| client.status == ClientStatus::Pending)
        })?;

        // Remove the later entry first so that `i` stays valid.
        let mut p1 = self.0.remove(j)?;
        let mut p0 = self.0.remove(i)?;

        // Both clients have left the queue and are now in a game.
        p0.status = ClientStatus::Running;
        p1.status = ClientStatus::Running;

        Some(Match { p0, p1, seed })
    }
}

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

impl fmt::Debug for MatchmakingQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(
                self.0
                    .iter()
                    .map(|client| (&client.username, client.status)),
            )
            .finish()
    }
}
