use std::{io, sync::mpsc::{Receiver, Sender}};

use crate::{bot::bot::{MultiPlayerBot, TetrisAction}, server::server::ServerCmd};

pub enum ClientCmd {
    MatchMake,
    Input(TetrisAction)
}

enum ClientStatus {
    Pending,
    Running,
    GameOver
}

pub struct GameResult(bool);

struct GameConnection {
    
}

impl GameConnection {
    pub fn play<B: MultiPlayerBot>(self, bot: B) -> io::Result<GameResult> {

    }
}

// Connection to server
pub struct Client <B: MultiPlayerBot> {
    status: ClientStatus,
    rx: Receiver<ServerCmd>,
    tx: Sender<ClientCmd>,
    bot: B,
}

impl Client {
    // Some connection logic here...

    pub fn register(server_addr: &str, username: &str) -> io::Result<Self> {
        
    }

    pub fn matchmake(&mut self) -> io::Result<GameConnection> {

    }

    pub fn leaderboard(&mut self) -> io::Result<Leaderboard> {

    }
}
