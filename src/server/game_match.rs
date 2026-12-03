use crate::server::client_conn::ClientConn;

pub struct GameMatch {
    p1: ClientConn,
    p2: ClientConn,
    seed: [u8; 16],
}

impl GameMatch {
    pub fn new(p1: ClientConn, p2: ClientConn, seed: [u8; 16]) -> Self {
        todo!()
    }
}
