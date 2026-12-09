use core::time;
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    fs::write,
    net::TcpStream,
    str::FromStr,
    sync::{
        Arc, Condvar, Mutex, WaitTimeoutResult,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    thread::spawn,
    time::{Duration, Instant},
};

use tungstenite::{Message, WebSocket, accept, protocol::frame::coding::CloseCode::Status};

use crate::{
    client::client::{ClientCmd, GameResult},
    game::tetromino::TetrisAction::S,
    server::{
        game_match::{self, GameMatch, MatchResult},
        leaderboard::{LEADERBOARD_SAVE_PATH, Leaderboard},
        protocol::{NonBlockingReceiver, NonBlockingSender, ProtocolError},
        server::{ServerCmd, ServerConfig, TICK_RATE, valid_username},
        server_conn::ServerConn,
        waiting_list::WaitingList,
    },
};

const MAX_MATCH_WORKER: usize = 8;

struct MultiThreadedServerState {
    pub leaderboard: Mutex<Leaderboard>,
    pub waiting_list: Mutex<WaitingList<MultiThreadedSender, MultiThreadedReceiver>>,
    pub config: ServerConfig,
    // manages all matches
    tickers: Mutex<Vec<Ticker>>,
    // sender to send match to ticker
    tx: Sender<GameMatch<MultiThreadedSender, MultiThreadedReceiver>>,
}

impl MultiThreadedServerState {
    fn save_leaderboard(&self) {
        let snapshot = {
            let mut leaderboard = self.leaderboard.lock().unwrap();
            leaderboard.show()
        };
        if let Err(err) = write(LEADERBOARD_SAVE_PATH, snapshot) {
            eprintln!("tetris-server: cannot save leaderboard: {err}");
        }
    }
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
struct WrappedMatch {
    time: Instant,
    game_match: GameMatch<MultiThreadedSender, MultiThreadedReceiver>,
    tx: Sender<MatchResult>,
}

impl PartialEq for WrappedMatch {
    fn eq(&self, other: &Self) -> bool {
        self.time.eq(&other.time)
    }
}

impl Eq for WrappedMatch {}

impl PartialOrd for WrappedMatch {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.time.partial_cmp(&other.time)
    }
}

impl Ord for WrappedMatch {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.time.cmp(&other.time)
    }
}

#[derive(Debug, PartialEq)]
enum TickerStatus {
    Pending,
    Running,
    Terminated,
}

#[derive(Debug)]
struct Ticker {
    workload: Arc<AtomicUsize>, // for workload balance
    /// CondVar notify when BinaryHeap is not empty
    game_matches: Arc<(Condvar, Mutex<BinaryHeap<Reverse<WrappedMatch>>>)>,
    interval: Duration,
    status: TickerStatus,
}

impl Ticker {
    fn new() -> Self {
        let interval = Duration::from_nanos(1e9 as u64 / TICK_RATE);
        Self {
            workload: Arc::new(AtomicUsize::new(0)),
            game_matches: Arc::new((Condvar::new(), Mutex::new(BinaryHeap::new()))),
            interval,
            status: TickerStatus::Pending,
        }
    }

    fn add_match(
        &mut self,
        game_match: GameMatch<MultiThreadedSender, MultiThreadedReceiver>,
        tx: Sender<MatchResult>,
    ) {
        let mut matches = self.game_matches.1.lock().unwrap();
        matches.push(Reverse(WrappedMatch {
            time: Instant::now() + self.interval,
            game_match,
            tx,
        }));

        if 0 == self.workload.fetch_add(1, Ordering::Release) {
            self.game_matches.0.notify_one();
        }
    }

    fn run(&mut self) {
        if self.status != TickerStatus::Pending {
            return;
        }
        self.status = TickerStatus::Running;

        let matches_clone = Arc::clone(&self.game_matches);
        let workload_clone = Arc::clone(&self.workload);
        let interval = self.interval.clone();

        spawn(move || {
            loop {
                let mut matches = matches_clone.1.lock().unwrap();

                match matches.peek() {
                    Some(Reverse(m)) => {
                        let duration = m.time - Instant::now();
                        if duration > Duration::from_nanos(0) {
                            // wake up when new match comes or timeout
                            let (m, t) = matches_clone.0.wait_timeout(matches, duration).unwrap();
                            if !t.timed_out() {
                                // if wake up due to adding a new match
                                // although this should not happen
                                continue;
                            }
                            matches = m;
                        }
                    }
                    None => {
                        // heap is empty
                        matches = matches_clone.0.wait(matches).unwrap();
                        continue;
                    }
                }

                match matches.pop() {
                    Some(Reverse(WrappedMatch {
                        time,
                        mut game_match,
                        tx,
                    })) => {
                        if let Ok(Some(result)) = game_match.tick() {
                            let _ = tx.send(result);
                            workload_clone.fetch_sub(1, Ordering::Release);
                        } else {
                            matches.push(Reverse(WrappedMatch {
                                // assume now is earlier than time + interval
                                time: time + interval,
                                game_match,
                                tx,
                            }));
                        }
                    }
                    None => {}
                }
            }
        });
    }
}

pub struct MultiThreadedServer {
    /// state shared by all websockets
    state: Arc<MultiThreadedServerState>,
}

impl MultiThreadedServer {
    pub fn new() -> Self {
        Self::with_config(ServerConfig::default())
    }

    pub fn with_config(config: ServerConfig) -> Self {
        let (tx, rx) = channel();
        let mut tickers = Vec::with_capacity(MAX_MATCH_WORKER);

        for _ in 0..MAX_MATCH_WORKER {
            tickers.push(Ticker::new());
            tickers.last_mut().unwrap().run();
        }

        Self {
            state: Arc::new(MultiThreadedServerState {
                leaderboard: Mutex::new(Leaderboard::new()),
                waiting_list: Mutex::new(WaitingList::new()),
                config,
                tickers: Mutex::new(tickers),
                tx,
            }),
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

            let state_clone = Arc::clone(&self.state);
            spawn(move || Self::handle_socket(ws, state_clone));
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
    fn handle_socket(socket: WebSocket<TcpStream>, state: Arc<MultiThreadedServerState>) {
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

        // tx to send message to game_match (is some only when game starts)
        let mut match_tx = None;
        // username while this socket sits in the matchmaking queue
        let mut queued_username: Option<String> = None;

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
                            let registered = valid_username(&username)
                                && state.leaderboard.lock().unwrap().register(username).is_ok();
                            if registered {
                                // state.save_leaderboard();
                                let response = ServerCmd::RegisterSuccess.to_string();
                                client_tx.send(response);
                            } else {
                                let response = ServerCmd::Rejected.to_string();
                                client_tx.send(response);
                            }
                        }
                        ClientCmd::Leaderboard => {
                            let mut leaderboard = state.leaderboard.lock().unwrap();
                            let len = leaderboard.len();
                            let lb_str = leaderboard.show(); // lb_str: leaderboard string
                            let response =
                                format!("{}{}", ServerCmd::Leaderboard(len).to_string(), lb_str);
                            client_tx.send(response);
                        }
                        ClientCmd::MatchMake(username) => {
                            let (tx, rx) = channel();
                            let conn = ServerConn::new(
                                username.clone(),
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
                            queued_username = Some(username);
                            client_tx.send(ServerCmd::Queuing.to_string());

                            // Pair
                            if let Some(mut game_match) = waiting_list.try_pair(&state.config) {
                                drop(waiting_list); // unlock

                                // You are p2, you should send game_match to ticker
                                let state_clone = Arc::clone(&state);
                                spawn(move || {
                                    game_match.init();

                                    let mut tickers = state_clone.tickers.lock().unwrap();
                                    // use Ordering::Relaxed because we don't need workload to be so balanced
                                    // and we want this function as fast as possible.
                                    let Some(ticker) = tickers
                                        .iter_mut()
                                        .min_by_key(|t| t.workload.load(Ordering::Relaxed))
                                    else {
                                        return; // no ticker
                                    };

                                    // register game_match
                                    let (tx, rx) = channel();
                                    ticker.add_match(game_match, tx);

                                    let Ok(result) = rx.recv() else {
                                        return;
                                    };

                                    let mut leaderboard = state_clone.leaderboard.lock().unwrap();
                                    let _ = leaderboard.update(
                                        [&result.p1_username, &result.p2_username],
                                        [result.p1_result, result.p2_result],
                                    );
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
        if let Some(username) = queued_username {
            let _ = state.waiting_list.lock().unwrap().remove(&username);
        }
    }
}
