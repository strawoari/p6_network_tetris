use std::{fmt::Display, io, str::FromStr};

use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};

use crate::{
    bot::bot::TetrisAction, client::client_conn::ClientConn, server::protocol::ProtocolError,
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
        // cannot use to_ascii_lowercase, it will change usernames
        // let s = s.to_ascii_lowercase();
        let mut s = s.trim().split_whitespace();
        let Some(cmd) = s.next() else {
            return Err(Self::Err::ParseServerCmdError);
        };

        match cmd.to_ascii_lowercase().as_str() {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameResult {
    Win,
    Loss,
    Draw,
}

impl Display for GameResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GameResult::Win => write!(f, "WIN"),
            GameResult::Loss => write!(f, "LOSS"),
            GameResult::Draw => write!(f, "DRAW"),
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
    tcp_stream: BufReader<TcpStream>,
}

impl Client {
    /// Web socket. Demo: https://github.coecis.cornell.edu/cs4414-f26/demo-sse-ws
    /// and https://medium.com/@itsuki.enjoy/rust-websocket-with-axum-for-realtime-communications-49a93468268f
    pub async fn register(server_addr: &str, username: &str) -> io::Result<Self> {
        let Ok(tcp_stream) = TcpStream::connect(server_addr).await else {
            return Err(io::Error::from(io::ErrorKind::NotConnected));
        };
        let _ = tcp_stream.set_nodelay(true);

        // let config = PathBuf::from("resources");
        Ok(Self {
            username: String::from(username),
            tcp_stream: BufReader::new(tcp_stream),
        })
    }

    pub fn matchmake(&mut self) -> io::Result<ClientConn<'_>> {
        Ok(ClientConn::new(&mut self.tcp_stream))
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
        let tcp_stream = self.tcp_stream.get_mut();
        tcp_stream
            .write_all(line.as_bytes())
            .await
            .map_err(io::Error::other)?;

        // in case line doesn't end with '\n'
        if !line.ends_with('\n') {
            tcp_stream
                .write_all(b"\n")
                .await
                .map_err(io::Error::other)?;
        }
        Ok(())
    }

    /// Waits for the next text message from the server and return it.
    /// Return NotConnected if the server closes connection.
    pub async fn recv_line(&mut self) -> io::Result<String> {
        let mut buf = String::new();
        match self.tcp_stream.read_line(&mut buf).await {
            Ok(0) => Err(io::Error::from(io::ErrorKind::NotConnected)),
            Ok(_) => Ok(buf),
            Err(err) => Err(io::Error::other(err)),
        }
    }
}
