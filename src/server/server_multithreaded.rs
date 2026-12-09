use std::{
    collections::BinaryHeap,
    net::TcpStream,
    str::FromStr,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    thread::spawn,
    time::{Duration, Instant},
};

use tungstenite::{Message, WebSocket, accept};

use crate::{
    client::client::ClientCmd,
    server::{
        game_match::{self, GameMatch},
        leaderboard::Leaderboard,
        protocol::{NonBlockingReceiver, NonBlockingSender, ProtocolError},
        server::{ServerCmd, ServerConfig, TICK_RATE},
        server_conn::ServerConn,
        waiting_list::WaitingList,
    },
};

const MAX_MATCH_WORKER: usize = 8;

struct MultiThreadedServerState {
    pub leaderboard: Mutex<Leaderboard>,
    pub waiting_list: Mutex<WaitingList<MultiThreadedSender, MultiThreadedReceiver>>,
    pub config: ServerConfig,
}

#[derive(Debug)]
struct MultiThreadedSender(Sender<String>);

#[derive(Debug)]
struct MultiThreadedReceiver(Receiver<String>);

impl NonBlockingSender for MultiThreadedSender {
    fn send(&self, msg: String) -> Result<(), ProtocolError> {
        if self.0.send(msg).is_err() {
            Err(ProtocolError::ServerSendingMsgError)
        } else {
            Ok(())
        }
    }
}

impl NonBlockingReceiver for MultiThreadedReceiver {
    fn try_recv(&mut self) -> Result<Option<String>, ProtocolError> {
        match self.0.try_recv() {
            Ok(msg) => Ok(Some(msg)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(ProtocolError::ServerReceivingMsgError),
        }
    }
}

#[derive(Debug)]
struct WrappedMatch(
    Instant,
    GameMatch<MultiThreadedSender, MultiThreadedReceiver>,
);

impl PartialEq for WrappedMatch {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq(&other.0)
    }
}

impl Eq for WrappedMatch {}

impl PartialOrd for WrappedMatch {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(&other.0)
    }
}

impl Ord for WrappedMatch {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

#[derive(Debug, Clone)]
struct Ticker {
    count: usize,
    game_matches: Arc<Mutex<BinaryHeap<WrappedMatch>>>,
    interval: Duration,
}

impl Ticker {
    fn new() -> Self {
        let interval = Duration::from_nanos(1e9 as u64 / TICK_RATE);
        Self {
            count: 0,
            game_matches: Arc::new(Mutex::new(BinaryHeap::new())),
            interval,
        }
    }

    /// for workload balance
    fn count(&self) -> usize {
        self.count
    }

    fn add_match(&mut self, game_match: GameMatch<MultiThreadedSender, MultiThreadedReceiver>) {
        self.game_matches
            .lock()
            .unwrap()
            .push(WrappedMatch(Instant::now() + self.interval, game_match));
        self.count += 1;
    }

    fn run(&self) {
        let matches_clone = Arc::clone(&self.game_matches);
        spawn(move || 
            // TODO: use convar to prevent spinning
            loop {
            match matches_clone.lock().unwrap().pop() {
                    Some(WrappedMatch(time, game_match)) => {
                        todo!()
                    },
                    None => {}
                }
            }
        );
    }
}

pub struct MultiThreadedServer {
    /// state shared by all websockets
    state: Arc<MultiThreadedServerState>,
    // manages all matches
    tickers: Vec<Ticker>,
    // sender to send match to ticker
    tx: Sender<GameMatch<MultiThreadedSender, MultiThreadedReceiver>>,
}

impl MultiThreadedServer {
    pub fn new() -> Self {
        Self::with_config(ServerConfig::default())
    }

    pub fn with_config(config: ServerConfig) -> Self {
        let (tx, rx) = channel();
        let tickers = vec![Ticker::new(); MAX_MATCH_WORKER];
        for ticker in &tickers {
            ticker.run();
        }

        Self {
            state: Arc::new(MultiThreadedServerState {
                leaderboard: Mutex::new(Leaderboard::new()),
                waiting_list: Mutex::new(WaitingList::new()),
                config,
            }),
            tickers,
            tx,
        }
    }

    pub fn launch(&self) {
        // Bind to the address of --port
        let addr = self.state.config.addr.clone();
        let listener = match std::net::TcpListener::bind(&addr) {
            Ok(listener) => listener,
            Err(err) => {
                eprintln!("Failed to bind {}: {}", addr, err);
                return;
            }
        };
        println!("Listening on {}", addr);

        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            // send messages as soon as possible
            stream.set_nodelay(true);

            let ws;

            match accept(stream) {
                Ok(socket) => ws = socket,
                Err(error) => {
                    eprintln!("Error upgrading websocket: {}", error.to_string());
                    continue;
                }
            };

            self.handle_socket(ws);
        }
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
    fn handle_socket(&self, socket: WebSocket<TcpStream>) {
        let (client_tx, client_rx) = channel::<String>();
        let socket = Arc::new(Mutex::new(socket));
        let socket_clone = Arc::clone(&socket);

        // When a client connects to server, launch this write_task
        let relay = spawn(move || {
            while let Ok(msg) = client_rx.recv() {
                // relay message
                if socket_clone.lock().unwrap().send(msg.into()).is_err() {
                    break;
                }
            }
        });

        let state = Arc::clone(&self.state);
        // tx to send message to game_match (is some only when game starts)
        let mut match_tx = None;

        while let Ok(msg) = socket.lock().unwrap().read() {
            match msg {
                Message::Text(text) => {
                    let Ok(cmd) = ClientCmd::from_str(text.trim()) else {
                        eprintln!("Invalid client cmd: {}", text);
                        continue;
                    };

                    // serve
                    match cmd {
                        ClientCmd::Register(username) => {
                            if state
                                .leaderboard
                                .lock()
                                .unwrap()
                                .register(username)
                                .is_err()
                            {
                                let response = ServerCmd::Rejected.to_string();
                                client_tx.send(response);
                            } else {
                                let response = ServerCmd::RegisterSuccess.to_string();
                                client_tx.send(response);
                            }
                        }
                        ClientCmd::Leaderboard => {
                            let mut leaderboard = state.leaderboard.lock().unwrap();
                            let len = leaderboard.len();
                            let lb_str = leaderboard.show();
                            let response =
                                format!("{}{}", ServerCmd::Leaderboard(len).to_string(), lb_str);
                            client_tx.send(response);
                        }
                        ClientCmd::MatchMake(username) => {
                            let (tx, rx) = channel();
                            let conn = ServerConn::new(
                                username,
                                MultiThreadedSender(client_tx.clone()),
                                MultiThreadedReceiver(rx),
                            );

                            let mut waiting_list = state.waiting_list.lock().unwrap();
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

                                // You are p2, you should send game_match to ticker
                                let state = Arc::clone(&state);
                                spawn(move || {
                                    game_match.init();

                                    let res: game_match::MatchResult = todo!("receive GameResult from ticker");

                                    let mut leaderboard = state.leaderboard.lock().unwrap();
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
                Message::Binary(_) | Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
            }
        }

        // drop tx and relay will exit loop. Then it can join
        drop(client_tx);
        relay.join();
    }
}
