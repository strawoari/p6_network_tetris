use crate::server::{protocol::{NonBlockingReceiver, NonBlockingSender}, server_conn::ServerConn};

/// Two connections playing it plus the seed.
pub struct GameMatch<S, R> where S: NonBlockingSender, R: NonBlockingReceiver {
    pub p1: ServerConn<S, R>,
    pub p2: ServerConn<S, R>,
    pub seed: [u8; 16],
}

impl <S, R> GameMatch <S, R> where S: NonBlockingSender, R: NonBlockingReceiver {
    pub fn new(p1: ServerConn<S, R>, p2: ServerConn<S, R>) -> Self {
        todo!("Generate a seed");
        // Self { p1, p2, seed }
    }

    pub fn play(&self) {
        todo!();
    }
}

