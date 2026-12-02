use std::{fmt::Display, str::FromStr};

use axum::{
    Router,
    extract::{State, WebSocketUpgrade, ws::WebSocket},
    response::IntoResponse,
    routing::get,
};
use futures_util::StreamExt;
use tokio::sync::broadcast::{self, Sender};

use crate::{bot::bot::TetrisAction, client::client::GameResult, server::protocol::ProtocolError};

const MAX_MESSAGES: usize = 3;
pub const LOCAL_ADDR: &str = "127.0.0.1:1234";

pub enum ServerCmd {
    Queuing,
    GameStart {
        player: u32,
        seed: usize,
    },
    GameOver(GameResult),
    Frame {
        frame: u32,
        p1_action: TetrisAction,
        p2_action: TetrisAction,
    },
}

impl FromStr for ServerCmd {
    type Err = ProtocolError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut s = s.split(' ');
        let Some(cmd) = s.next() else {
            return Err(ProtocolError::ParseServerCmdError);
        };

        match cmd {
            "queuing" => Ok(ServerCmd::Queuing),
            "game_start" => {
                let Some(player) = s.next() else {
                    return Err(ProtocolError::ParseServerCmdError);
                };
                let Ok(player) = player.parse::<u32>() else {
                    return Err(ProtocolError::ParseServerCmdError);
                };
                let Some(seed) = s.next() else {
                    return Err(ProtocolError::ParseServerCmdError);
                };
                if let Ok(seed) = seed.parse::<usize>() {
                    Ok(ServerCmd::GameStart { player, seed })
                } else {
                    Err(ProtocolError::ParseServerCmdError)
                }
            }
            "frame" => {
                let Some(frame) = s.next() else {
                    return Err(ProtocolError::ParseServerCmdError);
                };
                let Ok(frame) = frame.parse::<u32>() else {
                    return Err(ProtocolError::ParseServerCmdError);
                };
                let Some(p1_action) = s.next() else {
                    return Err(ProtocolError::ParseServerCmdError);
                };
                let Some(p2_action) = s.next() else {
                    return Err(ProtocolError::ParseServerCmdError);
                };
                Ok(ServerCmd::Frame {
                    frame,
                    p1_action: p1_action.try_into()?,
                    p2_action: p2_action.try_into()?,
                })
            }
            "game_over" => match s.next() {
                Some("win") => Ok(ServerCmd::GameOver(GameResult::Win)),
                Some("lose") => Ok(ServerCmd::GameOver(GameResult::Lose)),
                _ => Err(ProtocolError::ParseServerCmdError),
            },
            _ => Err(ProtocolError::ParseServerCmdError),
        }
    }
}

/// auto implement .to_string()
impl Display for ServerCmd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServerCmd::Queuing => write!(f, "queuing"),
            ServerCmd::GameStart { player, seed } => write!(f, "game_start {} {}", player, seed),
            ServerCmd::GameOver(result) => write!(f, "{}", result.to_string()),
            ServerCmd::Frame {
                frame,
                p1_action,
                p2_action,
            } => write!(f, "frame {} {} {}", frame, p1_action, p2_action),
        }
    }
}

struct Server {}

impl Server {
    #[tokio::main]
    pub async fn run() {
        let (tx, _rx) = broadcast::channel(MAX_MESSAGES);

        let app = Router::new()
            .route("/ws", get(Self::ws_handler))
            .with_state(tx.clone());

        // Bind to an address and run the server
        let listener = tokio::net::TcpListener::bind(LOCAL_ADDR).await.unwrap();
        println!("Listening on {}", LOCAL_ADDR);

        axum::serve(listener, app).await.unwrap();
    }

    /// Upgrade to websocket
    async fn ws_handler(
        ws: WebSocketUpgrade,
        State(tx): State<Sender<String>>,
    ) -> impl IntoResponse {
        ws.on_failed_upgrade(|error| eprintln!("Error upgrading websocket: {}", error))
            .on_upgrade(move |socket| Self::handle_socket(socket, tx))
    }

    async fn handle_socket(socket: WebSocket, tx: Sender<String>) {
        let (mut sender, _) = socket.split();
        let mut rx = tx.subscribe();

        tokio::spawn(async move {
            while let Ok(msg) = rx.recv().await {
                todo!();
            }
        });
    }
}
