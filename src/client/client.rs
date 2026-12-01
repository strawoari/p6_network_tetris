use std::{
    io,
    path::{Path, PathBuf},
};

use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

use crate::bot::bot::{MultiBot, MultiPlayerBot, TetrisAction};

pub enum ClientCmd {
    MatchMake,
    Input(TetrisAction),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientStatus {
    Pending,
    Running,
    GameOver,
}

pub enum GameResult {
    Win,
    Lose,
}

struct GameConnection {}
struct Leaderboard {}

impl GameConnection {
    pub fn play<B: MultiPlayerBot>(self, bot: B) -> io::Result<GameResult> {
        todo!();
    }
}

// Connection to server
pub struct Client {
    pub(crate) username: String,
    pub(crate) status: ClientStatus,
    ws_stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
    bot: MultiBot,
}

impl Client {
    /// Web socket. Demo: https://github.coecis.cornell.edu/cs4414-f26/demo-sse-ws
    pub async fn register(server_addr: &str, username: &str) -> io::Result<Self> {
        let mut addr = "ws://".to_string();
        addr.push_str(server_addr);
        let Ok((ws_stream, _response)) = connect_async(addr.as_str()).await else {
            return Err(io::Error::from(io::ErrorKind::NotConnected));
        };

        let config = PathBuf::from("resources");
        Ok(Self {
            username: String::from(username),
            status: ClientStatus::Pending,
            ws_stream,
            bot: MultiBot::new(Path::new(&config)),
        })
    }

    pub fn matchmake(&mut self) -> io::Result<GameConnection> {
        todo!();
    }

    pub fn leaderboard(&mut self) -> io::Result<Leaderboard> {
        todo!();
    }
}
