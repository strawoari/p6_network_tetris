use crate::server::client_conn::ClientConn;

/// Two connections playing it plus the seed.
pub struct GameMatch {
    pub p1: ClientConn,
    pub p2: ClientConn,
    pub seed: [u8; 16],
}

impl GameMatch {
    pub fn new(p1: ClientConn, p2: ClientConn, seed: [u8; 16]) -> Self {
        Self { p1, p2, seed }
    }
}
