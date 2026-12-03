use std::{fmt::Display, str::FromStr, sync::Arc};

use axum::{
    Router, extract::{State, WebSocketUpgrade, ws::{Message, WebSocket}}, response::IntoResponse, routing::get,
};
use futures_util::StreamExt;
use tokio::sync::{Mutex, mpsc::unbounded_channel};

use crate::{bot::bot::TetrisAction, client::client::{ClientCmd, GameResult}, server::{leaderboard::Leaderboard, protocol::ProtocolError, waiting_list::WaitingList}};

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
        let mut s = s.trim().split_whitespace();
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
            Self::GameOver(result) => write!(f, "game_over {}\n", result.to_string()),
            Self::Frame {
                frame,
                p1_action,
                p2_action,
            } => write!(f, "frame {} {} {}\n", frame, p1_action, p2_action),
        }
    }
}

pub struct ServerState {
    pub leaderboard: Mutex<Leaderboard>,
    pub waiting_list: Mutex<WaitingList>,
}

pub struct Server {
    /// state shared by all websockets
    state: Arc<ServerState>,
}

impl Server {
    pub fn new() -> Self {
        Self{
            state: Arc::new(ServerState{
                leaderboard: Mutex::new(Leaderboard::new()),
                waiting_list: Mutex::new(WaitingList::new())
            })
        }
    }

    pub async fn run(&self) {
        let app = Router::new()
            .route("/ws", get(Self::ws_handler))
            .with_state(Arc::clone(&self.state));

        // Bind to an address and run the server
        let listener = tokio::net::TcpListener::bind(LOCAL_ADDR).await.unwrap();
        println!("Listening on {}", LOCAL_ADDR);

        axum::serve(listener, app).await.unwrap();
    }

    /// Upgrade to websocket
    async fn ws_handler(
        ws: WebSocketUpgrade,
        State(tx): State<Arc<ServerState>>,
    ) -> impl IntoResponse {
        ws.on_failed_upgrade(|error| eprintln!("Error upgrading websocket: {}", error))
            .on_upgrade(move |socket| Self::handle_socket(socket, tx))
    }

    async fn handle_socket(socket: WebSocket, state: Arc<ServerState>) {
        // communication between server's websocket and client's websocket
        // ws_tx(server) and ws_rx(server) communicate with ws_stream(client)
        let (mut ws_tx, mut ws_rx) = socket.split();

        // communicate with a small thread (relay) of server
        // this thread will send every received from server
        // by ws_tx(server) to ws_stream(client). Same when 
        // receiving.
        let (mut client_tx, mut client_rx) = unbounded_channel::<String>();

        // When a client connects to server, launch this write_task
        let relay = tokio::spawn(async move {
            while let Some(msg) = client_rx.recv().await {
                // relay message
                if client_tx.send(msg).is_err() {
                    break;
                }
            }
        });

        while let Some(Ok(msg)) = ws_rx.next().await {
            match msg {
                Message::Text(text) => {
                    let Ok(cmd) = ClientCmd::from_str(text.trim()) else {
                        eprintln!("Invalid client cmd: {}", text);
                        continue;
                    };
                    Self::serve(cmd);
                }
                Message::Close(_) => break,
                _ => panic!("Message don't support"),
            }
        }
        // join
        relay.abort();
    }

    fn serve(cmd: ClientCmd) -> Option<String> {
        println!("Received: {}", cmd);
        None
        // TODO: 
        // match cmd {
        //     ClientCmd::Register(username) => todo!(),
        //     ClientCmd::Leaderboard => todo!(),
        //     ClientCmd::MatchMake => todo!(),
        //     ClientCmd::Input(action) => todo!(),
        // }
    }
}
