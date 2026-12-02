use std::{fmt::Display, io, path::PathBuf, str::FromStr};

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, Utf8Bytes},
};

use crate::{
    bot::bot::{MultiPlayerBot, TetrisAction}, server::{matchmaking::Match, protocol::ProtocolError, server::ServerCmd},
};

pub enum ClientCmd {
    Leaderboard,
    Register(String),
    MatchMake,
    Input(TetrisAction),
}

/// Convert string into ClientCmd
/// e.g. "INPUT L" will be converted to 
/// Ok(ClientCmd::Input(TetrisAction::L))
/// If string cannot be converted, return 
/// Err(ProtocolError::ParseClientCmdError)
impl FromStr for ClientCmd {
    type Err = ProtocolError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.to_ascii_lowercase();
        let mut s = s.split(' ');
        let Some(cmd) = s.next() else {
            return Err(Self::Err::ParseServerCmdError);
        };

        match cmd {
            "matchmake" => Ok(Self::MatchMake),
            "input" => {
                let Some(action) = s.next() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                let Ok(action) = action.try_into() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                Ok(Self::Input(action))
            },
            _ => Err(Self::Err::ParseClientCmdError)
        }
    }
}

/// Auto impl to_string for ClientCmd
impl Display for ClientCmd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MatchMake => write!(f, "matchmake\n"),
            Self::Input(action) => write!(f, "input {}\n", action),
            Self::Register(name) => write!(f, "register {}\n", name),
            Self::Leaderboard => write!(f, "leaderboard"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientStatus {
    Pending,
    Running,
    GameOver,
}

#[derive(Debug, PartialEq, Eq)]
pub enum GameResult {
    Win,
    Lose,
    Draw,
}

impl Display for GameResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GameResult::Win => write!(f, "win"),
            GameResult::Lose => write!(f, "lose"),
            GameResult::Draw => write!(f, "draw"),
        }
    }
}

#[derive(Debug)]
enum ClientError {
    ParseFailed,
}

pub struct GameConnection<'a> {
    /// player 0 or 1
    player: Option<u32>, 
    frame: u32,
    pub(crate) status: ClientStatus,
    ws_stream: &'a mut WebSocketStream<MaybeTlsStream<TcpStream>>,
}
struct Leaderboard {}

impl<'a> GameConnection<'a> {
    pub fn new(ws_stream: &'a mut WebSocketStream<MaybeTlsStream<TcpStream>>) -> Self {
        Self { 
            frame: 0,
            player: None, 
            status: ClientStatus::Pending,
            ws_stream 
        }
    }

    pub async fn play<B: MultiPlayerBot>(mut self, mut bot: B) -> io::Result<GameResult> {
        let result: Option<GameResult> = None;
        while let Some(frame_res) = self.ws_stream.next().await {
            let Ok(msg) = frame_res else {
                return Err(io::Error::from(io::ErrorKind::NetworkDown));
            };
            match msg {
                Message::Text(txt) => {
                    let cmd = GameConnection::parse(txt).unwrap();
                    let response = self.step(cmd, &mut bot);
                    if let Some(response) = response {
                        self.ws_stream.send(Message::Text(response.into()));
                    }
                }
                _ => panic!("Only accepts text messages."),
            }
        }
        result.ok_or(io::Error::from(io::ErrorKind::Other))
    }

    fn parse(txt: Utf8Bytes) -> Result<ServerCmd, ClientError> {
        let txt = txt.parse::<String>().unwrap();
        let Ok(cmd) = ServerCmd::from_str(txt.as_str()) else {
            return Err(ClientError::ParseFailed);
        };
        Ok(cmd)
    }

    fn step<B: MultiPlayerBot>(&mut self, cmd: ServerCmd, bot: &mut B) -> Option<String> {
        let response = match cmd {
            ServerCmd::Queuing => { None },
            ServerCmd::GameStart { player, seed } => {
                if player > 1 { panic!() }
                // set player
                self.player = Some(player);
                self.status = ClientStatus::Running;

                // TODO: use seed to initialize bot

                Some(ClientCmd::Input(bot.get_move()))
            },
            ServerCmd::Frame { frame, p1_action, p2_action } => {
                assert!(self.frame == frame);
                if self.player == Some(0) {
                    // p1 is self
                    bot.update_with(&[p1_action, p2_action]);
                } else {
                    bot.update_with(&[p2_action, p1_action]);
                }
                self.frame += 1;
                Some(ClientCmd::Input(bot.get_move()))
            },
            ServerCmd::GameOver(result) => {
                match result {
                    GameResult::Win => println!("Win!"),
                    GameResult::Lose => println!("Lose"),
                    GameResult::Draw => println!("Draw"),
                };
                self.status = ClientStatus::GameOver;
                None
            }
        };

        // don't forget converting to upper case
        response.map(|res| 
            res.to_string().to_ascii_uppercase())
    }
}

// Connection to server
pub struct Client {
    pub(crate) username: String,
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
            ws_stream,
        })
    }

    pub fn matchmake(&mut self) -> io::Result<GameConnection> {
        Ok(GameConnection::new(&mut self.ws_stream))
    }

    pub fn leaderboard(&mut self) -> io::Result<Leaderboard> {
        todo!();
    }
}
