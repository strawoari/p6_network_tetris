use std::{collections::HashMap, fmt::Display, str::FromStr};

use axum::{
    Router,
    extract::{State, WebSocketUpgrade, ws::WebSocket},
    response::IntoResponse,
    routing::get,
};
use futures_util::StreamExt;
use tokio::sync::broadcast::{self, Sender};

use crate::{bot::bot::TetrisAction, client::client::{ClientCmd, GameResult}, server::{leaderboard::Leaderboard, protocol::ProtocolError}};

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

/// Convert string into ClientCmd
/// e.g. "FRAME 0 L H" will be converted 
/// to Ok(ServerCmd::Frame { frame: 0, 
/// p1_action: TetrisAction::L, p2_action: TetrisAction:: H})
/// If string cannot be converted, return 
/// Err(ProtocolError::ParseClientCmdError)
impl FromStr for ServerCmd {
    type Err = ProtocolError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s= s.to_ascii_lowercase();
        let mut s = s.split(' ');
        let Some(cmd) = s.next() else {
            return Err(Self::Err::ParseServerCmdError);
        };

        match cmd {
            "queuing" => Ok(Self::Queuing),
            "game_start" => {
                let Some(player) = s.next() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                let Ok(player) = player.parse::<u32>() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                let Some(seed) = s.next() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                if let Ok(seed) = seed.parse::<usize>() {
                    Ok(Self::GameStart { player, seed })
                } else {
                    Err(Self::Err::ParseServerCmdError)
                }
            }
            "frame" => {
                let Some(frame) = s.next() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                let Ok(frame) = frame.parse::<u32>() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                let Some(p1_action) = s.next() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                let Some(p2_action) = s.next() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                Ok(Self::Frame {
                    frame,
                    p1_action: p1_action.try_into()?,
                    p2_action: p2_action.try_into()?,
                })
            }
            "game_over" => match s.next() {
                Some("win") => Ok(Self::GameOver(GameResult::Win)),
                Some("lose") => Ok(Self::GameOver(GameResult::Lose)),
                _ => Err(Self::Err::ParseServerCmdError),
            },
            _ => Err(Self::Err::ParseServerCmdError),
        }
    }
}

/// auto implement .to_string()
impl Display for ServerCmd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Queuing => write!(f, "queuing\n"),
            Self::GameStart { player, seed } => write!(f, "game_start {} {}\n", player, seed),
            Self::GameOver(result) => write!(f, "{}\n", result.to_string()),
            Self::Frame {
                frame,
                p1_action,
                p2_action,
            } => write!(f, "frame {} {} {}\n", frame, p1_action, p2_action),
        }
    }
}

struct Server {
    leaderboard: Leaderboard,
}

impl Server {
    pub fn new() -> Self {
        Self{
            leaderboard: Leaderboard::new()
        }
    }

    #[tokio::main]
    pub async fn run(&self) {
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

        // When a client connects to server
        tokio::spawn(async move {
            // Server logic for this client
            while let Ok(msg) = rx.recv().await {
                let Ok(cmd) = ClientCmd::from_str(&msg) else {
                    panic!("Cannot parse client command: {}", msg)
                };
                if let Some(response) = Server::serve(cmd) {
                    tx.send(response);
                }
            }
        });
    }

    fn serve(cmd: ClientCmd) -> Option<String> {
        match cmd {
            ClientCmd::Register(username) => todo!(),
            ClientCmd::Leaderboard => todo!(),
            ClientCmd::MatchMake => todo!(),
            ClientCmd::Input(action) => todo!(),
        }
    }
}
