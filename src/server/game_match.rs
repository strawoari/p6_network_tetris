use crate::{
    client::client::GameResult,
    server::{
        protocol::{NonBlockingReceiver, NonBlockingSender},
        server_conn::ServerConn,
    },
};

pub struct MatchResult {
    pub p1_username: String,
    pub p2_username: String,
    pub p1_result: GameResult,
    pub p2_result: GameResult,
}

/// Two connections playing it plus the seed.
pub struct GameMatch<S, R>
where
    S: NonBlockingSender,
    R: NonBlockingReceiver,
{
    pub p1: ServerConn<S, R>,
    pub p2: ServerConn<S, R>,
    pub seed: [u8; 16],
}

impl<S, R> GameMatch<S, R>
where
    S: NonBlockingSender,
    R: NonBlockingReceiver,
{
    pub fn new(p1: ServerConn<S, R>, p2: ServerConn<S, R>) -> Self {
        todo!("Generate a seed");
        // Self { p1, p2, seed }
    }

    pub fn init(&self) {
        todo!();
    }

    pub fn tick(&self) -> Option<MatchResult> {
        todo!()
    }
}
