use std::{fmt::Display, io, str::FromStr};

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

use crate::{
    bot::bot::TetrisAction,
    client::client_conn::ClientConn,
    server::{
        leaderboard::{self, Leaderboard},
        protocol::ProtocolError,
    },
};

#[derive(Debug, Clone, PartialEq)]
pub enum ClientCmd {
    Leaderboard,
    Register(String),
    MatchMake(String),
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
        let mut s = s.trim().split_whitespace();
        let Some(cmd) = s.next() else {
            return Err(Self::Err::ParseServerCmdError);
        };

        match cmd {
            "matchmake" => {
                let Some(username) = s.next() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                Ok(Self::MatchMake(String::from(username)))
            }
            "input" => {
                let Some(action) = s.next() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                let Ok(action) = action.try_into() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                Ok(Self::Input(action))
            }
            "register" => {
                let Some(username) = s.next() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                Ok(Self::Register(username.to_owned()))
            }
            "leaderboard" => Ok(Self::Leaderboard),
            _ => Err(Self::Err::ParseClientCmdError),
        }
    }
}

/// Auto impl to_string for ClientCmd
impl Display for ClientCmd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MatchMake(username) => write!(f, "MATCHMAKE {}\n", username),
            Self::Input(action) => write!(f, "INPUT {}\n", action),
            Self::Register(username) => write!(f, "REGISTER {}\n", username),
            Self::Leaderboard => write!(f, "LEADERBOARD\n"),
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
pub enum ClientError {
    ParseFailed,
}

// Connection to server
pub struct Client {
    pub username: String,
    ws_stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl Client {
    /// Web socket. Demo: https://github.coecis.cornell.edu/cs4414-f26/demo-sse-ws
    /// and https://medium.com/@itsuki.enjoy/rust-websocket-with-axum-for-realtime-communications-49a93468268f
    pub async fn register(server_addr: &str, username: &str) -> io::Result<Self> {
        let addr = format!("ws://{}/ws", server_addr);
        let Ok((ws_stream, _response)) = connect_async(addr).await else {
            return Err(io::Error::from(io::ErrorKind::NotConnected));
        };

        // let config = PathBuf::from("resources");
        Ok(Self {
            username: String::from(username),
            ws_stream,
        })
    }

    pub fn matchmake(&mut self) -> io::Result<ClientConn> {
        Ok(ClientConn::new(&mut self.ws_stream))
    }

    /// Only return the leaderboard string
    /// reconstruct a Leaderboard struct is expensive
    pub async fn leaderboard(&mut self) -> io::Result<String> {
        if self
            .send_line(&ClientCmd::Leaderboard.to_string())
            .await
            .is_err()
        {
            return Err(io::Error::from(io::ErrorKind::NotConnected));
        }

        self.recv_line().await
    }

    /// Sends e.g.`REGISTER ...`, `LEADERBOARD` to the server.
    pub async fn send_line(&mut self, line: &str) -> io::Result<()> {
        self.ws_stream
            .send(Message::Text(line.to_owned().into()))
            .await
            .map_err(io::Error::other)
    }

    /// Waits for the next text message from the server and return it.
    /// Return NotConnected if the server closes connection.
    pub async fn recv_line(&mut self) -> io::Result<String> {
        loop {
            let Some(msg) = self.ws_stream.next().await else {
                return Err(io::Error::from(io::ErrorKind::NotConnected));
            };
            match msg {
                Ok(Message::Text(text)) => return Ok(text.as_str().to_owned()),
                Ok(Message::Close(_)) => {
                    return Err(io::Error::from(io::ErrorKind::NotConnected));
                }
                Ok(_) => continue,
                Err(err) => return Err(io::Error::other(err)),
            }
        }
    }
}
