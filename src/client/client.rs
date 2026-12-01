use std::{
    io,
    path::{PathBuf},
};

use futures_util::{StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::{Message, Utf8Bytes}};

use crate::{bot::bot::{MultiPlayerBot, TetrisAction}, server::server::ServerCmd};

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

enum ClientError {
    ParseFailed,
}

pub struct GameConnection <'a> {
    ws_stream: &'a WebSocketStream<MaybeTlsStream<TcpStream>>,
}
struct Leaderboard {}

impl <'a> GameConnection<'a> {
    pub fn new(ws_stream: &'a WebSocketStream<MaybeTlsStream<TcpStream>>) -> Self {
        Self { ws_stream }
    }

    pub fn play<B: MultiPlayerBot>(self, bot: B) -> io::Result<GameResult> {
        while let Some(frame_res) = self.ws_stream.next().await {
            let msg = frame_res?;
            match msg {
                Message::Text(txt) => {
                    let cmd = GameConnection::parse(txt).unwrap();
                    self.step(cmd);
                    self.send()
                }
                _ => panic!()
            }
        }
        ()
    }

    fn parse(txt: Utf8Bytes) -> Result<ServerCmd, ClientError> {
        let txt = txt.parse::<String>().unwrap().to_ascii_lowercase();
        let mut txt = txt.split(' ');
        match txt.next() {
            Some(cmd) => {
                match cmd {
                    "queuing" => Ok(ServerCmd::Queuing),
                    "game_start" => {
                        match txt.next() {
                            Some(player) => {
                                if let Ok(player) = player.parse::<u32>() {
                                    match txt.next() {
                                        Some(seed) => {
                                            if let Ok(seed) = seed.parse::<usize>() {
                                                Ok(ServerCmd::GameStart { player, seed })
                                            } else {
                                                Err(ClientError::ParseFailed)
                                            }
                                        }
                                        None => Err(ClientError::ParseFailed)
                                    }
                                } else {
                                    Err(ClientError::ParseFailed)
                                }
                            }
                            None => Err(ClientError::ParseFailed)
                        }
                    },
                    "input" => todo!(),
                    "frame" => todo!(),
                    "game_over" => {
                        match txt.next() {
                            Some("win") => Ok(ServerCmd::GameOver(GameResult::Win)),
                            Some("lose") => Ok(ServerCmd::GameOver(GameResult::Lose)),
                            _ => Err(ClientError::ParseFailed)
                        }
                    }
                    _ => Err(ClientError::ParseFailed)
                }
            }
            None => Err(ClientError::ParseFailed)
        }
    }

    fn step(self, cmd: ServerCmd) {
        todo!()
    }
}

// Connection to server
pub struct Client {
    pub(crate) username: String,
    pub(crate) status: ClientStatus,
    ws_stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl Client {
    /// Web socket. Demo: https://github.coecis.cornell.edu/cs4414-f26/demo-sse-ws
    /// and https://medium.com/@itsuki.enjoy/rust-websocket-with-axum-for-realtime-communications-49a93468268f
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
            ws_stream
        })
    }

    pub fn matchmake(&mut self) -> io::Result<GameConnection> {
        Ok(GameConnection::new(&self.ws_stream))
    }

    pub fn leaderboard(&mut self) -> io::Result<Leaderboard> {
        todo!();
    }
}
