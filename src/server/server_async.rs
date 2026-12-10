use std::{
    collections::HashSet, path::{Path, PathBuf}, str::FromStr, sync::Arc,
};

use axum::{
    Router, extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    }, response::IntoResponse, routing::get, serve::{Listener, ListenerExt},
};
use futures_util::{SinkExt, StreamExt};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader}, net::TcpStream, sync::{
        Mutex,
        mpsc::{UnboundedReceiver, UnboundedSender, error::TryRecvError, unbounded_channel},
    }, time,
};

use crate::{
    client::client::ClientCmd,
    server::{
        leaderboard::{LEADERBOARD_SAVE_PATH, Leaderboard},
        protocol::{NonBlockingReceiver, NonBlockingSender, ProtocolError},
        server::{ServerCmd, ServerConfig, TICK_RATE, valid_username},
        server_conn::ServerConn,
        waiting_list::WaitingList,
    },
};

struct AsyncServerState {
    pub leaderboard: Mutex<Leaderboard>,
    pub waiting_list: Mutex<WaitingList<AsyncSender, AsyncReceiver>>,
    /// Usernames whose game is still running
    pub in_game: Mutex<HashSet<String>>,
    pub config: ServerConfig,
}

impl AsyncServerState {
    async fn save_leaderboard(&self) {
        let snapshot = {
            let mut leaderboard = self.leaderboard.lock().await;
            leaderboard.show()
        };
        if let Err(err) = tokio::fs::write(LEADERBOARD_SAVE_PATH, snapshot).await {
            eprintln!("tetris-server: cannot save leaderboard: {err}");
        }
    }
}

struct AsyncSender(UnboundedSender<String>);
struct AsyncReceiver(UnboundedReceiver<String>);

impl NonBlockingSender for AsyncSender {
    fn send(&self, msg: String) -> Result<(), ProtocolError> {
        if self.0.send(msg).is_err() {
            Err(ProtocolError::ServerSendingMsgError)
        } else {
            Ok(())
        }
    }
}

impl NonBlockingReceiver for AsyncReceiver {
    fn try_recv(&mut self) -> Result<Option<String>, ProtocolError> {
        match self.0.try_recv() {
            Ok(msg) => Ok(Some(msg)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(ProtocolError::ServerReceivingMsgError),
        }
    }
}

pub struct AsyncServer {
    /// state shared by all websockets
    state: Arc<AsyncServerState>,
}

impl AsyncServer {
    pub fn new() -> Self {
        Self::with_config(ServerConfig::default())
    }

    pub fn with_config(config: ServerConfig) -> Self {
        Self {
            state: Arc::new(AsyncServerState {
                leaderboard: Mutex::new(Leaderboard::from_path(&PathBuf::from(
                    LEADERBOARD_SAVE_PATH,
                ))),
                waiting_list: Mutex::new(WaitingList::new()),
                in_game: Mutex::new(HashSet::new()),
                config,
            }),
        }
    }

    pub async fn launch(&self) {
        // let app = Router::new()
        //     .route("/ws", get(Self::ws_handler))
        //     .with_state(Arc::clone(&self.state));

        // Bind to the address of --port
        let addr = self.state.config.addr.clone();
        let listener = match tokio::net::TcpListener::bind(&addr).await {
            Ok(listener) => {
                // set no delay: https://docs.rs/axum/latest/axum/serve/trait.ListenerExt.html
                // listener.tap_io(|tcp_stream| {
                //     if let Err(err) = tcp_stream.set_nodelay(true) {
                //         eprintln!("failed to set TCP_NODELAY on incoming connection: {err:#}");
                //         return;
                //     }
                // })
                listener
            }
            Err(err) => {
                eprintln!("Failed to bind {}: {}", addr, err);
                return;
            }
        };
        println!("Listening on {}", addr);

        // The leaderboard is saved here so it survives server restarts.
        if let Some(dir) = Path::new(LEADERBOARD_SAVE_PATH).parent() {
            if let Err(err) = tokio::fs::create_dir_all(dir).await {
                eprintln!(
                    "tetris-server: cannot make leaderboard dir for save `{}`: {err}",
                    dir.display()
                );
            }
        }

        // axum::serve(listener, app).await.unwrap();

        // replace websocket with tcp stream
        loop {
            // tokio TcpListener uses accept rather than incoming
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            stream.set_nodelay(true);

            let state_clone = Arc::clone(&self.state);

            tokio::spawn(
                async move {
                    Self::handle_socket(stream, state_clone).await;
                }
            );
        }
    }

    /// Upgrade to websocket
    // async fn ws_handler(
    //     ws: WebSocketUpgrade,
    //     State(state): State<Arc<AsyncServerState>>,
    // ) -> impl IntoResponse {
    //     ws.on_failed_upgrade(|error| eprintln!("Error upgrading websocket: {}", error))
    //         .on_upgrade(move |socket| Self::handle_socket(socket, state))
    // }

    /// When game has not started:
    /// server -> [channel tx] -> relay -> [server ws tx] ->
    /// client -> [client ws tx] -> [server ws rx] -> server
    ///
    /// When game starts:
    /// server -> [channel tx 2] -> game match -> [channel tx (cloned)] ->
    /// relay -> [server ws tx] -> client -> [client ws tx] -> [server ws rx]
    /// -> server
    ///
    /// This design is to make sure all send and recv in game match
    /// won't block game match (so it can record time correctly)
    async fn handle_socket(socket: TcpStream, state: Arc<AsyncServerState>) {
        // web socket stream
        // let (mut ws_tx, mut ws_rx) = socket.split();

        // tcp reader and writer
        let (mut tcp_reader, mut tcp_writer) = socket.into_split();
        let mut reader = BufReader::new(tcp_reader);

        let (client_tx, mut client_rx) = unbounded_channel::<String>();

        // When a client connects to server, launch this write_task
        let relay = tokio::spawn(async move {
            while let Some(msg) = client_rx.recv().await {
                // relay message
                if tcp_writer.write_all(&msg.into_bytes()).await.is_err() {
                    break;
                }
            }
        });

        // tx to send message to game_match (is some only when game starts)
        let mut match_tx = None;
        // username while this socket sits in the matchmaking queue
        let mut queued_username: Option<String> = None;

        let mut line = String::new();

        loop {
            line.clear();
            match reader.read_line(&mut line).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let Ok(cmd) = ClientCmd::from_str(line.trim()) else {
                        eprintln!("Invalid client cmd: {}", line.trim());
                        continue;
                    };

                    // serve
                    match cmd {
                        ClientCmd::Register(username) => {
                            let registered = valid_username(&username)
                                && state.leaderboard.lock().await.register(username).is_ok();
                            if registered {
                                // state.save_leaderboard().await;
                                let response = ServerCmd::RegisterSuccess.to_string();
                                client_tx.send(response);
                            } else {
                                let response = ServerCmd::Rejected.to_string();
                                client_tx.send(response);
                            }
                        }
                        ClientCmd::Leaderboard => {
                            let mut leaderboard = state.leaderboard.lock().await;
                            let len = leaderboard.len();
                            let lb_str = leaderboard.show();
                            let response =
                                format!("{}{}", ServerCmd::Leaderboard(len).to_string(), lb_str);
                            client_tx.send(response);
                        }
                        ClientCmd::MatchMake(username) => {
                            // Invalid / unregistered / already playing bots cannot enter the queue.
                            let registered =
                                state.leaderboard.lock().await.is_registered(&username);
                            let busy = state.in_game.lock().await.contains(&username);
                            if !valid_username(&username) || !registered || busy {
                                client_tx.send(ServerCmd::Rejected.to_string());
                                continue;
                            }

                            let (tx, rx) = unbounded_channel();
                            let conn = ServerConn::new(
                                username.clone(),
                                AsyncSender(client_tx.clone()),
                                AsyncReceiver(rx),
                            );

                            let mut waiting_list = state.waiting_list.lock().await;
                            if waiting_list.add(conn).is_err() {
                                client_tx.send(ServerCmd::Rejected.to_string());
                                continue;
                            }

                            // Successfully add to waiting list
                            match_tx = Some(tx);
                            queued_username = Some(username);
                            client_tx.send(ServerCmd::Queuing.to_string());

                            // Pair
                            if let Some(mut game_match) = waiting_list.try_pair(&state.config) {
                                drop(waiting_list); // unlock

                                // Both players are in a game til EOG.
                                let names = game_match.usernames().map(str::to_owned);
                                state.in_game.lock().await.extend(names.iter().cloned());

                                let state_clone = Arc::clone(&state);
                                tokio::spawn(async move {
                                    let _ = game_match.init();

                                    // https://docs.rs/tokio/latest/tokio/time/fn.interval.html
                                    // https://docs.rs/tokio/latest/tokio/time/enum.MissedTickBehavior.html
                                    let mut interval = time::interval(time::Duration::from_nanos(
                                        1e9 as u64 / TICK_RATE,
                                    ));
                                    interval
                                        .set_missed_tick_behavior(time::MissedTickBehavior::Skip);

                                    let res = loop {
                                        interval.tick().await;

                                        if let Ok(Some(result)) = game_match.tick() {
                                            break result;
                                        }
                                    };

                                    // don't use runtime threads for trace/tick records?
                                    let _ = tokio::task::spawn_blocking(move || {
                                        game_match.write_outputs()
                                    })
                                    .await;

                                    {
                                        let mut leaderboard = state_clone.leaderboard.lock().await;
                                        let _ = leaderboard.update(
                                            [&res.p1_username, &res.p2_username],
                                            [res.p1_result, res.p2_result],
                                        );
                                    }
                                    // state_clone.save_leaderboard().await;

                                    let mut in_game = state_clone.in_game.lock().await;
                                    for name in &names {
                                        in_game.remove(name);
                                    }
                                });
                            } else {
                                // You are p1, you should waite for opponent,
                                // don't launch game_match thread
                                drop(waiting_list); // unnecessary
                                continue;
                            };
                        }
                        ClientCmd::Input(_action) => {
                            // Don't accept input commands when game is not on
                            if let Some(tx) = &match_tx {
                                if tx.send(cmd.to_string()).is_err() {
                                    // in case of game match accidentally exit
                                    match_tx = None;
                                    client_tx.send(ServerCmd::Rejected.to_string());
                                }
                            } else {
                                client_tx.send(ServerCmd::Rejected.to_string());
                            };
                        }
                    };
                }
            }
        }
        // A bot that disconnects while queued leaves the matchmaking queue.
        relay.abort();
        if let Some(username) = queued_username {
            let _ = state.waiting_list.lock().await.remove(&username);
        }
    }
}
