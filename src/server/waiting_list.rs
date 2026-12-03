use std::collections::VecDeque;
use std::fmt;

use crate::server::client_conn::ClientConn;
use crate::server::game_match::GameMatch;

//FIFO
pub struct waiting_list(VecDeque<ClientConn>);

impl waiting_list {
    pub fn new() -> Self {
        Self(VecDeque::new())
    }

    // fn push(&mut self, client: ClientConn) {
    //     self.0.push_back(client);
    // }

    // fn remove(&mut self, index: usize) -> Option<ClientConn> {
    //     self.0.remove(index)
    // }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Pairs the two longest-waiting still-pending clients and returns them with `seed`.
    /// Return None if fewer than two clients can be paired.
    pub fn try_pair(&mut self, seed: [u8; 16]) -> Option<GameMatch> {
        if self.0.len() < 2 {
            return None;
        }
        // Remove the later entry first so that `i` stays valid.
        let p1 = self.0.pop_front()?;
        let p2 = self.0.pop_front()?;

        Some(GameMatch::new(p1, p2, seed))
    }
}


impl fmt::Debug for waiting_list {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(
                self.0
                    .iter()
                    .map(|client| client.username()),
            )
            .finish()
    }
}
