use std::{io, str::FromStr};

use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};

use crate::{
    bot::bot::MultiPlayerBot,
    client::client::{ClientCmd, ClientError, ClientStatus, GameResult},
    game::bag_randomizer::seed_from_u64,
    server::server::ServerCmd,
};

pub struct ClientConn<'a> {
    /// player 0 or 1
    player: Option<u8>,
    frame: u32,
    pub(crate) status: ClientStatus,
    tcp_stream: &'a mut BufReader<TcpStream>,
}

impl<'a> ClientConn<'a> {
    pub fn new(tcp_stream: &'a mut BufReader<TcpStream>) -> Self {
        Self {
            frame: 0,
            player: None,
            status: ClientStatus::Pending,
            tcp_stream,
        }
    }

    pub async fn play<B, F>(mut self, make_bot: F) -> io::Result<GameResult>
    where
        B: MultiPlayerBot,
        F: FnOnce([u8; 16]) -> B,
    {
        // The bot is created when GAME_START arrives
        let mut make_bot = Some(make_bot);
        let mut bot: Option<B> = None;
        let mut result: Option<GameResult> = None;
        let mut buf = String::new();

        loop {
            buf.clear();
            match self.tcp_stream.read_line(&mut buf).await {
                Ok(0) => break, // EOF: server closed connection
                Err(_) => return Err(io::Error::from(io::ErrorKind::NotConnected)),
                Ok(_) => {
                    let Ok(cmd) = ClientConn::parse(buf.as_str()) else {
                        // Ignore lines this client cannot parse.
                        continue;
                    };
                    let response = match cmd {
                        ServerCmd::Queuing => None,
                        ServerCmd::GameStart { player, seed } => {
                            if self.status == ClientStatus::Running {
                                // this is duplicate GAME_START, ignore
                                continue;
                            }
                            self.player = Some(player);
                            self.status = ClientStatus::Running;

                            let bot = bot.insert(make_bot.take().unwrap()(seed_from_u64(seed)));
                            Some(ClientCmd::Input(bot.get_move()))
                        }
                        ServerCmd::Frame {
                            frame,
                            p1_action,
                            p2_action,
                        } => {
                            let Some(player) = self.player else {
                                // Ignore frames before GAME_START.
                                continue;
                            };
                            if frame < self.frame {
                                // Stale frame.
                                continue;
                            }
                            let Some(bot) = bot.as_mut() else {
                                continue;
                            };
                            if player == 0 {
                                // p1 is self
                                bot.update_with(&[p1_action, p2_action]);
                            } else {
                                bot.update_with(&[p2_action, p1_action]);
                            }
                            self.frame = frame.saturating_add(1);
                            Some(ClientCmd::Input(bot.get_move()))
                        }
                        ServerCmd::GameOver(game_result) => {
                            self.status = ClientStatus::GameOver;
                            result = Some(game_result);
                            break;
                        }
                        ServerCmd::Leaderboard(_) | ServerCmd::RegisterSuccess => None,
                        ServerCmd::Rejected => {
                            return Err(io::Error::other("server rejected request"));
                        }
                    };

                    if let Some(response) = response {
                        if self
                            .tcp_stream
                            .get_mut()
                            .write_all(response.to_string().as_bytes())
                            .await
                            .is_err()
                        {
                            return Err(io::Error::from(io::ErrorKind::NotConnected));
                        }
                    }
                }
            }
        }
        result.ok_or(io::Error::other("connection closed before GAME_OVER"))
    }

    fn parse(txt: &str) -> Result<ServerCmd, ClientError> {
        ServerCmd::from_str(txt).map_err(|_| ClientError::ParseFailed)
    }
}
