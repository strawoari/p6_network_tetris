use std::{fmt::Display, ops::Deref, str::FromStr, sync::{Arc, mpsc::Sender}};

use axum::{
    Router, extract::{State, WebSocketUpgrade, ws::{Message, WebSocket}}, response::IntoResponse, routing::get,
};
use futures_util::{SinkExt, StreamExt, stream::SplitStream};
use tokio::sync::{Mutex, mpsc::unbounded_channel};

use crate::{bot::bot::TetrisAction, client::client::{ClientCmd, GameResult}, server::{server_conn::ServerConn, game_match::GameMatch, leaderboard::Leaderboard, protocol::ProtocolError, waiting_list::WaitingList}};

const MAX_MESSAGES: usize = 3;
pub const LOCAL_ADDR: &str = "127.0.0.1:1234";

#[derive(Debug, Clone, Copy)]
pub enum ServerMode {
    MultiThreaded,
    MultiProcess,
    Async
}

pub enum ServerCmd {
    Queuing,
    GameStart {
        player: u8, // can only be 0 or 1
        seed: usize,
    },
    GameOver(GameResult),
    Frame {
        frame: u32,
        p1_action: TetrisAction,
        p2_action: TetrisAction,
    },
    RegisterSuccess,
    Leaderboard(usize),
    Rejected, // all kinds of error -> err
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
                let Ok(player) = player.parse::<u8>() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                if player > 1 {
                    return Err(Self::Err::ParseServerCmdError);
                }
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
            "ok" => Ok(Self::RegisterSuccess),
            "err" => Ok(Self::Rejected),
            "leaderboard" => {
                let Some(n) = s.next() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                let Ok(n) = n.parse::<usize>() else {
                    return Err(Self::Err::ParseServerCmdError);
                };
                Ok(Self::Leaderboard(n))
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
            Self::RegisterSuccess => write!(f, "ok"),
            Self::Rejected => write!(f, "err"),
            Self::Leaderboard(n) => write!(f, "leaderboard {}", n),
        }
    }
}

pub struct ServerState {
    pub mode: ServerMode,
    pub leaderboard: Mutex<Leaderboard>,
    pub waiting_list: Mutex<WaitingList>,
}

pub struct Server {
    /// state shared by all websockets
    state: Arc<ServerState>,
}

impl Server {
    pub fn new(mode: ServerMode) -> Self {
        Self{
            state: Arc::new(ServerState{
                mode,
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
        State(state): State<Arc<ServerState>>,
    ) -> impl IntoResponse {
        ws.on_failed_upgrade(|error| eprintln!("Error upgrading websocket: {}", error))
            .on_upgrade(move |socket| Self::handle_socket(socket, state))
    }

    /// send messages: use client_tx
    /// receive messages: use ws_rx
    /// client_tx will send message to relay, and relay will send
    /// message to client through ws_tx
    /// ws_rx will receive messages from client directly
    async fn handle_socket(socket: WebSocket, state: Arc<ServerState>) {
        let (mut ws_tx, mut ws_rx) = socket.split();

        // communicate with a small thread (relay) of server
        // this thread will send every received from server
        // by ws_tx(server) to ws_stream(client). Same when 
        // receiving.
        let (client_tx, mut client_rx) = unbounded_channel::<String>();

        // When a client connects to server, launch this write_task
        let relay = tokio::spawn(async move {
            while let Some(msg) = client_rx.recv().await {
                // relay message
                if ws_tx.send(msg.into()).await.is_err() {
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

                    // serve
                    match cmd {
                        ClientCmd::Register(username) => {
                            if state.leaderboard.lock().await.register(username).is_err() {
                                let response = ServerCmd::Rejected.to_string().to_ascii_uppercase();
                                client_tx.send(response);
                            } else {
                                let response = ServerCmd::RegisterSuccess.to_string().to_ascii_uppercase();
                                client_tx.send(response);
                            }
                        },
                        ClientCmd::Leaderboard => {
                            let len = state.leaderboard.lock().await.len();
                            let lb_str = state.leaderboard.lock().await.to_string();
                            let response = format!("{}{}", ServerCmd::Leaderboard(len).to_string().to_ascii_uppercase(), lb_str);
                            client_tx.send(response);
                        },
                        ClientCmd::MatchMake(username) => {
                            // add to waiting list 
                            // don't need to deal with playing logic here!
                            // waiting list will run in another thread and 
                            // launch games in other threads.
                            let conn = ServerConn::new(username, client_tx.clone(), ws_rx);
                            if let Err(conn) = state.waiting_list.lock().await.add(conn) {
                                ws_rx = conn.close();
                                continue;
                            }
                            
                            ws_rx = match state.mode {
                                ServerMode::MultiThreaded => Self::multi_threaded_game(),
                                ServerMode::MultiProcess => Self::multi_threaded_game(),
                                ServerMode::Async => Self::async_game(),
                            };
                        },
                        ClientCmd::Input(_action) => {
                            // Don't accept input commands when game is not on
                            client_tx.send(ServerCmd::Rejected.to_string().to_ascii_uppercase());
                        },
                    };
                }
                Message::Close(_) => break,
                _ => panic!("Message type don't support."),
            }
        }
        // join
        relay.abort();
    }

    fn multi_threaded_game() -> SplitStream<WebSocket> {
        todo!()
    }

    fn multi_process_game() -> SplitStream<WebSocket> {
        todo!()
    }

    fn async_game() -> SplitStream<WebSocket> {
        todo!()
    }
}
