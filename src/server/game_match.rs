use crate::server::server_conn::ServerConn;

/// Two connections playing it plus the seed.
pub struct GameMatch {
    pub p1: ServerConn,
    pub p2: ServerConn,
    pub seed: [u8; 16],
}

impl GameMatch {
    pub fn new(p1: ServerConn, p2: ServerConn, seed: [u8; 16]) -> Self {
        Self { p1, p2, seed }
    }

    pub fn play(&self) {
        todo!();
    }
}
