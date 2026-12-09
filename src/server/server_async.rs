use std::{str::FromStr, sync::Arc};

use axum::{
    Router,
    extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::IntoResponse,
    routing::get,
    serve::ListenerExt,
};
use futures_util::{SinkExt, StreamExt};
use tokio::{
    sync::{
        Mutex,
        mpsc::{UnboundedReceiver, UnboundedSender, error::TryRecvError, unbounded_channel},
    },
    time,
};

use crate::{
    client::client::ClientCmd,
    server::{
        leaderboard::Leaderboard,
        protocol::{NonBlockingReceiver, NonBlockingSender, ProtocolError},
        server::{ServerCmd, ServerConfig, TICK_RATE},
        server_conn::ServerConn,
        waiting_list::WaitingList,
    },
};

struct AsyncServerState {
    pub leaderboard: Mutex<Leaderboard>,
    pub waiting_list: Mutex<WaitingList<AsyncSender, AsyncReceiver>>,
    pub config: ServerConfig,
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
                leaderboard: Mutex::new(Leaderboard::new()),
                waiting_list: Mutex::new(WaitingList::new()),
                config,
            }),
        }
    }

    pub async fn launch(&self) {
        let app = Router::new()
            .route("/ws", get(Self::ws_handler))
            .with_state(Arc::clone(&self.state));

        // Bind to the address of --port
        let addr = self.state.config.addr.clone();
        let listener = match tokio::net::TcpListener::bind(&addr).await {
            Ok(listener) => {
                // set no delay: https://docs.rs/axum/latest/axum/serve/trait.ListenerExt.html
                listener.tap_io(|tcp_stream| {
                    if let Err(err) = tcp_stream.set_nodelay(true) {
                        eprintln!("failed to set TCP_NODELAY on incoming connection: {err:#}");
                        return;
                    }
                })
            }
            Err(err) => {
                eprintln!("Failed to bind {}: {}", addr, err);
                return;
            }
        };
        println!("Listening on {}", addr);

        axum::serve(listener, app).await.unwrap();
    }

    /// Upgrade to websocket
    async fn ws_handler(
        ws: WebSocketUpgrade,
        State(state): State<Arc<AsyncServerState>>,
    ) -> impl IntoResponse {
        ws.on_failed_upgrade(|error| eprintln!("Error upgrading websocket: {}", error))
            .on_upgrade(move |socket| Self::handle_socket(socket, state))
    }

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
    async fn handle_socket(socket: WebSocket, state: Arc<AsyncServerState>) {
        // web socket stream
        let (mut ws_tx, mut ws_rx) = socket.split();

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

        // tx to send message to game_match (is some only when game starts)
        let mut match_tx = None;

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
                                let response = ServerCmd::Rejected.to_string();
                                client_tx.send(response);
                            } else {
                                let response = ServerCmd::RegisterSuccess.to_string();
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
                            let (tx, rx) = unbounded_channel();
                            let conn = ServerConn::new(
                                username,
                                AsyncSender(client_tx.clone()),
                                AsyncReceiver(rx),
                            );

                            let mut waiting_list = state.waiting_list.lock().await;
                            if let Err(conn) = waiting_list.add(conn) {
                                client_tx.send(ServerCmd::Rejected.to_string());
                                continue;
                            }

                            // Successfully add to waiting list
                            match_tx = Some(tx);
                            client_tx.send(ServerCmd::Queuing.to_string());

                            // Pair
                            if let Some(mut game_match) = waiting_list.try_pair(&state.config) {
                                drop(waiting_list); // unlock

                                // You are p2, you should spawn a game match thread
                                let state_clone = Arc::clone(&state);
                                tokio::spawn(async move {
                                    game_match.init();

                                    // https://docs.rs/tokio/latest/tokio/time/fn.interval.html
                                    // https://docs.rs/tokio/latest/tokio/time/enum.MissedTickBehavior.html
                                    let mut interval = time::interval(time::Duration::from_nanos(
                                        1e9 as u64 / TICK_RATE,
                                    ));
                                    interval
                                        .set_missed_tick_behavior(time::MissedTickBehavior::Skip);

                                    let res = loop {
                                        interval.tick().await;

                                        if let Ok(Some(res)) = game_match.tick() {
                                            break res;
                                        }
                                    };

                                    let mut leaderboard = state_clone.leaderboard.lock().await;
                                    leaderboard.update(
                                        [&res.p1_username, &res.p2_username],
                                        [res.p1_result, res.p2_result],
                                    )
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
                Message::Close(_) => break,
                Message::Binary(_) | Message::Ping(_) | Message::Pong(_) => {}
            }
        }
        // join
        relay.abort();
    }
}
