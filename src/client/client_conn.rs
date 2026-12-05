use std::{io, str::FromStr};

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{Message, Utf8Bytes},
};

use crate::{
    bot::bot::MultiPlayerBot,
    client::client::{ClientCmd, ClientError, ClientStatus, GameResult},
    server::{protocol::ProtocolError, server::ServerCmd},
};

pub struct ClientConn<'a> {
    /// player 0 or 1
    player: Option<u8>,
    frame: u32,
    pub(crate) status: ClientStatus,
    ws_stream: &'a mut WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl<'a> ClientConn<'a> {
    pub fn new(ws_stream: &'a mut WebSocketStream<MaybeTlsStream<TcpStream>>) -> Self {
        Self {
            frame: 0,
            player: None,
            status: ClientStatus::Pending,
            ws_stream,
        }
    }

    pub async fn play<B: MultiPlayerBot>(mut self, mut bot: B) -> io::Result<GameResult> {
        let mut result: Option<GameResult> = None;
        while let Some(frame_res) = self.ws_stream.next().await {
            let Ok(msg) = frame_res else {
                return Err(io::Error::from(io::ErrorKind::NotConnected));
            };
            match msg {
                Message::Text(txt) => {
                    let cmd = ClientConn::parse(txt).unwrap();
                    let response = match cmd {
                        ServerCmd::Queuing => None,
                        ServerCmd::GameStart { player, seed } => {
                            if player > 1 {
                                panic!()
                            }
                            // set player
                            self.player = Some(player);
                            self.status = ClientStatus::Running;

                            // TODO: use seed to initialize bot

                            Some(ClientCmd::Input(bot.get_move()))
                        }
                        ServerCmd::Frame {
                            frame,
                            p1_action,
                            p2_action,
                        } => {
                            assert!(self.frame == frame);
                            if self.player == Some(0) {
                                // p1 is self
                                bot.update_with(&[p1_action, p2_action]);
                            } else {
                                bot.update_with(&[p2_action, p1_action]);
                            }
                            self.frame += 1;
                            Some(ClientCmd::Input(bot.get_move()))
                        }
                        ServerCmd::GameOver(game_result) => {
                            self.status = ClientStatus::GameOver;
                            result = Some(game_result);
                            break;
                        }
                        ServerCmd::Leaderboard(n) => None,
                        ServerCmd::Rejected => None,
                        ServerCmd::RegisterSuccess => None,
                    };

                    if let Some(response) = response {
                        if self
                            .ws_stream
                            .send(Message::Text(response.to_string().into()))
                            .await
                            .is_err()
                        {
                            return Err(io::Error::from(io::ErrorKind::NotConnected));
                        }
                    }
                }
                Message::Close(_) => break,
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

    // no need for this right??
    // -> no, I will delete it in later commit
    // fn step<B: MultiPlayerBot>(
    //     &mut self,
    //     cmd: ServerCmd,
    //     bot: &mut B,
    //     ws_steam: &mut WebSocketStream<MaybeTlsStream<TcpStream>>,
    // ) -> Option<String> {
    //     todo!()
    // }
}
