// 1. One gateway process has all client sockets, leaderboard, matchmaking queue
// 2. Every game runs in its own child process (`--game-worker`):
//
// pipes:
// gateway -> worker: `p0 INPUT L`, `p1 QUIT`
// worker -> gateway: `p0 GAME_START 0 <seed>`, `p0 FRAME 3 H E`,
//                    and finally `RESULT win lose` before the worker exits.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    io::{self, ErrorKind, Read, Write},
    net::SocketAddr,
    os::fd::{AsFd, OwnedFd},
    path::PathBuf,
    process::{Child, Command, Stdio},
    rc::Rc,
    str::FromStr,
    time::{Duration, Instant},
};

use mio::{
    Events, Interest, Poll, Token,
    net::{TcpListener, TcpStream},
    unix::pipe::{self, Receiver as PipeReceiver, Sender as PipeSender},
};

use crate::{
    client::client::{ClientCmd, GameResult},
    game::setting::set_resources_dir,
    server::{
        game_match::{GameMatch, MatchResult},
        leaderboard::{LEADERBOARD_SAVE_PATH, Leaderboard},
        protocol::{NonBlockingReceiver, NonBlockingSender, ProtocolError},
        server::{ServerCmd, ServerConfig, TICK_RATE, valid_username},
        server_conn::ServerConn,
    },
};

// token for listener stream to pass to poll
const LISTENER: Token = Token(0);
// token the worker uses for its stdin pipe
const WORKER_INPUT: Token = Token(0);

const MAX_CLIENT_BUF: usize = 64 * 1024;

// connected client metadata for connected clients hashmap
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClientStatus {
    Idle,
    InGame,
    Queued,
}

struct ConnectedClient {
    username: Option<String>,
    comm: TcpStream,
    status: ClientStatus,
    data_buf: Vec<u8>,
    /// bytes waiting for the socket
    out_buf: Vec<u8>,
    /// game that client belongs to
    game: Option<Token>,
}

// game info metadata for ongoing games
struct GameInfo {
    /// usernames
    names: [String; 2],
    p1: Token,
    p2: Token,
    proc_handle: Child,
    res_pipe: PipeReceiver,
    cmd_pipe: PipeSender,
    /// bytes for the worker waiting for pipe
    to_child: Vec<u8>,
    /// partial line read from the worker
    child_buf: Vec<u8>,
    result: Option<[GameResult; 2]>,
    p1_dead: bool,
    p2_dead: bool,
}

pub struct MultiProcessServer {
    poll: Poll,
    events: Events,
    listener: TcpListener,
    ongoing_games: HashMap<Token, GameInfo>,
    current_clients: HashMap<Token, ConnectedClient>,
    /// matchmaking queue
    queue: VecDeque<Token>,
    /// usernames in games
    in_game: HashSet<String>,
    leaderboard: Leaderboard,
    leaderboard_path: PathBuf,
    next_token: usize,
    config: ServerConfig,
    /// executable spawned for every game
    worker_exe: PathBuf,
}

impl MultiProcessServer {
    pub fn new(config: ServerConfig) -> io::Result<Self> {
        Self::with_config(config)
    }

    pub fn with_config(config: ServerConfig) -> io::Result<Self> {
        let poll = Poll::new()?;
        let addr = config.addr.parse().map_err(|_| {
            io::Error::new(
                ErrorKind::InvalidInput,
                format!("bad address `{}`", config.addr),
            )
        })?;

        let mut listener = TcpListener::bind(addr)?;

        // register main listener stream to poll
        poll.registry()
            .register(&mut listener, LISTENER, Interest::READABLE)?;

        let leaderboard_path = PathBuf::from(LEADERBOARD_SAVE_PATH);
        let leaderboard = Leaderboard::from_path(&leaderboard_path);
        let worker_exe = std::env::var_os("TETRIS_SERVER_EXE")
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok())
            .unwrap_or_else(|| PathBuf::from("tetris-server"));

        Ok(Self {
            poll,
            events: Events::with_capacity(1024),
            listener,
            ongoing_games: HashMap::new(),
            current_clients: HashMap::new(),
            queue: VecDeque::new(),
            in_game: HashSet::new(),
            leaderboard,
            leaderboard_path,
            next_token: 1,
            config,
            worker_exe,
        })
    }

    pub fn with_leaderboard_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.leaderboard_path = path.into();
        self.leaderboard = Leaderboard::from_path(&self.leaderboard_path);
        self
    }

    /// Executable spawned for every game.
    pub fn with_worker_exe(mut self, exe: impl Into<PathBuf>) -> Self {
        self.worker_exe = exe.into();
        self
    }

    /// Address the listener is bound to.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    pub fn launch(&mut self) -> io::Result<()> {
        let addr = self.listener.local_addr()?;
        println!("Listening on {}", addr);

        // block on poll, then handle the tokens that are ready
        loop {
            // retry bytes that are waiting
            self.flush_pending_to_children();

            let timeout = if self.has_pending_to_child() {
                Some(Duration::from_millis(2))
            } else {
                None
            };
            self.poll.poll(&mut self.events, timeout)?;

            let ready: Vec<(Token, bool, bool, bool)> = self
                .events
                .iter()
                .map(|event| {
                    (
                        event.token(),
                        event.is_readable(),
                        event.is_writable(),
                        event.is_read_closed(),
                    )
                })
                .collect();

            for (token, readable, writable, read_closed) in ready {
                if let Err(err) = self.dispatch(token, readable, writable, read_closed) {
                    eprintln!("tetris-server: {err}");
                }
            }
        }
    }

    fn flush_pending_to_children(&mut self) {
        let mut broken = Vec::new();
        for (token, game) in self.ongoing_games.iter_mut() {
            if game.to_child.is_empty() {
                continue;
            }
            if flush_to_child(game).is_err() {
                broken.push(*token);
            }
        }
        for token in broken {
            self.finish_game(token);
        }
    }

    fn has_pending_to_child(&self) -> bool {
        self.ongoing_games
            .values()
            .any(|game| !game.to_child.is_empty())
    }

    fn alloc_token(&mut self) -> Token {
        let token = Token(self.next_token);
        self.next_token += 1;
        token
    }

    fn dispatch(
        &mut self,
        token: Token,
        readable: bool,
        writable: bool,
        read_closed: bool,
    ) -> io::Result<()> {
        if token == LISTENER {
            return self.accept_clients();
        }
        if self.current_clients.contains_key(&token) {
            if readable || read_closed {
                self.read_client(token)?;
            }
            if writable {
                self.flush_client(token)?;
            }
            return Ok(());
        }
        if self.ongoing_games.contains_key(&token) {
            if readable || read_closed {
                self.read_game(token)?;
            }
        }
        Ok(())
    }

    fn accept_clients(&mut self) -> io::Result<()> {
        loop {
            match self.listener.accept() {
                Ok((mut stream, _addr)) => {
                    // send messages as soon as possible
                    let _ = stream.set_nodelay(true);
                    let token = self.alloc_token();
                    self.poll
                        .registry()
                        .register(&mut stream, token, Interest::READABLE)?;
                    self.current_clients.insert(
                        token,
                        ConnectedClient {
                            username: None,
                            comm: stream,
                            status: ClientStatus::Idle,
                            data_buf: Vec::new(),
                            out_buf: Vec::new(),
                            game: None,
                        },
                    );
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
    }

    fn read_client(&mut self, token: Token) -> io::Result<()> {
        let mut buf = [0u8; 4096];
        let mut disconnected = false;
        let mut overflow = false;

        if let Some(client) = self.current_clients.get_mut(&token) {
            loop {
                match client.comm.read(&mut buf) {
                    Ok(0) => {
                        disconnected = true;
                        break;
                    }
                    Ok(n) => client.data_buf.extend_from_slice(&buf[..n]),
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            overflow = client.data_buf.len() > MAX_CLIENT_BUF;
        }

        self.serve_client_lines(token)?;

        if overflow || disconnected {
            self.disconnect_client(token);
        }
        Ok(())
    }

    fn take_client_lines(&mut self, token: Token) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(client) = self.current_clients.get_mut(&token) {
            while let Some(line) = take_line(&mut client.data_buf) {
                lines.push(line);
            }
        }
        lines
    }

    fn serve_client_lines(&mut self, token: Token) -> io::Result<()> {
        for line in self.take_client_lines(token) {
            if !self.current_clients.contains_key(&token) {
                break;
            }

            let Ok(cmd) = ClientCmd::from_str(line.trim()) else {
                eprintln!("Invalid client cmd: {}", line);
                self.send_to_client(token, &ServerCmd::Rejected.to_string());
                continue;
            };

            let in_game = self
                .current_clients
                .get(&token)
                .is_some_and(|client| client.game.is_some());

            match cmd {
                ClientCmd::Register(username) => {
                    let registered =
                        valid_username(&username) && self.leaderboard.register(username).is_ok();
                    let response = if registered {
                        ServerCmd::RegisterSuccess
                    } else {
                        ServerCmd::Rejected
                    };
                    self.send_to_client(token, &response.to_string());
                }
                // NEW: LEADERBOARD during a game -> ERR
                ClientCmd::Leaderboard if in_game => {
                    self.send_to_client(token, &ServerCmd::Rejected.to_string());
                }
                ClientCmd::Leaderboard => {
                    let len = self.leaderboard.len();
                    let response = format!(
                        "{}{}",
                        ServerCmd::Leaderboard(len).to_string(),
                        self.leaderboard.show()
                    );
                    self.send_to_client(token, &response);
                }
                ClientCmd::MatchMake(username) => self.matchmake(token, username),
                ClientCmd::Input(_) if !in_game => {
                    self.send_to_client(token, &ServerCmd::Rejected.to_string());
                }
                ClientCmd::Input(action) => self.forward_input(token, action),
            }
        }
        Ok(())
    }

    fn matchmake(&mut self, token: Token, username: String) {
        let queued = self.queue.iter().any(|queued| {
            self.current_clients
                .get(queued)
                .and_then(|client| client.username.as_deref())
                == Some(username.as_str())
        });
        let in_game_already = self
            .current_clients
            .get(&token)
            .is_none_or(|client| client.game.is_some());

        if !valid_username(&username)
            || !self.leaderboard.is_registered(&username)
            || self.in_game.contains(&username)
            || queued
            || in_game_already
        {
            self.send_to_client(token, &ServerCmd::Rejected.to_string());
            return;
        }

        let queued_ok = if let Some(client) = self.current_clients.get_mut(&token) {
            client.username = Some(username);
            client.status = ClientStatus::Queued;
            true
        } else {
            false
        };
        if !queued_ok {
            return;
        }

        self.queue.push_back(token);
        self.send_to_client(token, &ServerCmd::Queuing.to_string());
        self.try_pair();
    }

    fn forward_input(&mut self, token: Token, action: crate::game::tetromino::TetrisAction) {
        let Some(game_token) = self
            .current_clients
            .get(&token)
            .and_then(|client| client.game)
        else {
            // no token no game
            self.send_to_client(token, &ServerCmd::Rejected.to_string());
            return;
        };
        let Some(index) = self.game_player_index(game_token, token) else {
            return;
        };
        let dead = self.ongoing_games.get(&game_token).is_none_or(|game| {
            if index == 0 {
                game.p1_dead
            } else {
                game.p2_dead
            }
        });
        if dead {
            return;
        }

        let mut line = String::from(if index == 0 { "p0 " } else { "p1 " });
        line.push_str(&ClientCmd::Input(action).to_string());

        let mut failed = false;
        if let Some(game) = self.ongoing_games.get_mut(&game_token) {
            game.to_child.extend_from_slice(line.as_bytes());
            failed = flush_to_child(game).is_err();
        }
        if failed {
            self.finish_game(game_token);
        }
    }

    fn game_player_index(&self, game_token: Token, client_token: Token) -> Option<usize> {
        let game = self.ongoing_games.get(&game_token)?;
        if game.p1 == client_token {
            Some(0)
        } else if game.p2 == client_token {
            Some(1)
        } else {
            None
        }
    }

    fn send_to_client(&mut self, token: Token, msg: &str) {
        let mut failed = false;
        if let Some(client) = self.current_clients.get_mut(&token) {
            client.out_buf.extend_from_slice(msg.as_bytes());
            if flush_out(client).is_err() {
                failed = true;
            } else if !client.out_buf.is_empty() {
                let _ = self.poll.registry().reregister(
                    &mut client.comm,
                    token,
                    Interest::READABLE | Interest::WRITABLE,
                );
            }
        }
        if failed {
            self.disconnect_client(token);
        }
    }

    fn flush_client(&mut self, token: Token) -> io::Result<()> {
        let mut failed = false;
        if let Some(client) = self.current_clients.get_mut(&token) {
            if flush_out(client).is_err() {
                failed = true;
            } else {
                let interest = if client.out_buf.is_empty() {
                    Interest::READABLE
                } else {
                    Interest::READABLE | Interest::WRITABLE
                };
                let _ = self
                    .poll
                    .registry()
                    .reregister(&mut client.comm, token, interest);
            }
        }
        if failed {
            self.disconnect_client(token);
        }
        Ok(())
    }

    fn disconnect_client(&mut self, token: Token) {
        let Some(client) = self.current_clients.remove(&token) else {
            return;
        };

        self.queue.retain(|queued| *queued != token);

        // a client that disconnects while in game invalidates
        if let Some(game_token) = client.game {
            if let Some(game) = self.ongoing_games.get_mut(&game_token) {
                let index = if game.p1 == token { 0 } else { 1 };
                if index == 0 {
                    game.p1_dead = true;
                } else {
                    game.p2_dead = true;
                }
                let quit = if index == 0 {
                    b"p0 QUIT\n" as &[u8]
                } else {
                    b"p1 QUIT\n" as &[u8]
                };
                game.to_child.extend_from_slice(quit);
                let _ = flush_to_child(game);
            }
        }
    }

    fn client_is_queued(&self, token: Token) -> bool {
        self.current_clients
            .get(&token)
            .is_some_and(|client| client.status == ClientStatus::Queued && client.game.is_none())
    }

    fn try_pair(&mut self) {
        while self.queue.len() >= 2 {
            let Some(first) = self.queue.pop_front() else {
                break;
            };
            if !self.client_is_queued(first) {
                continue;
            }

            let mut second = None;
            while let Some(candidate) = self.queue.pop_front() {
                if self.client_is_queued(candidate) {
                    second = Some(candidate);
                    break;
                }
            }
            let Some(second) = second else {
                // no opponent rn, keep waiting
                self.queue.push_front(first);
                break;
            };

            if let Err(err) = self.spawn_game(first, second) {
                eprintln!("tetris-server: cannot start game process: {err}");
                self.reject_client(first);
                self.reject_client(second);
            }
        }
    }

    fn reject_client(&mut self, token: Token) {
        if let Some(client) = self.current_clients.get_mut(&token) {
            client.status = ClientStatus::Idle;
            client.game = None;
        }
        self.send_to_client(token, &ServerCmd::Rejected.to_string());
    }

    fn spawn_game(&mut self, first: Token, second: Token) -> io::Result<()> {
        let name0 = self
            .current_clients
            .get(&first)
            .and_then(|client| client.username.clone());
        let name1 = self
            .current_clients
            .get(&second)
            .and_then(|client| client.username.clone());
        let (Some(name0), Some(name1)) = (name0, name1) else {
            return Err(io::Error::other(
                "client disappeared before the game started",
            ));
        };

        // gateway -> worker
        let (cmd_pipe, worker_stdin) = pipe::new()?;
        // worker -> gateway
        let (worker_stdout, res_pipe) = pipe::new()?;

        let mut command = Command::new(&self.worker_exe);
        command
            .arg("--game-worker")
            .arg("--resources")
            .arg(&self.config.resources)
            .arg("--max-game-ticks")
            .arg(self.config.max_game_ticks.to_string())
            .arg("--p0")
            .arg(&name0)
            .arg("--p1")
            .arg(&name1)
            .stdin(Stdio::from(OwnedFd::from(worker_stdin)))
            .stdout(Stdio::from(OwnedFd::from(worker_stdout)))
            .stderr(Stdio::inherit());
        if let Some(dir) = &self.config.trace_dir {
            command.arg("--trace-dir").arg(dir);
        }
        if let Some(dir) = &self.config.tick_stats_dir {
            command.arg("--tick-stats").arg(dir);
        }

        let proc_handle = command.spawn()?;

        let token = self.alloc_token();
        let mut res_pipe = res_pipe;
        if let Err(err) = self
            .poll
            .registry()
            .register(&mut res_pipe, token, Interest::READABLE)
        {
            let mut proc_handle = proc_handle;
            let _ = proc_handle.kill();
            let _ = proc_handle.wait();
            return Err(err);
        }

        for (client_token, name) in [(first, &name0), (second, &name1)] {
            if let Some(client) = self.current_clients.get_mut(&client_token) {
                client.status = ClientStatus::InGame;
                client.game = Some(token);
            }
            self.in_game.insert(name.clone());
        }

        self.ongoing_games.insert(
            token,
            GameInfo {
                names: [name0, name1],
                p1: first,
                p2: second,
                proc_handle,
                res_pipe,
                cmd_pipe,
                to_child: Vec::new(),
                child_buf: Vec::new(),
                result: None,
                p1_dead: false,
                p2_dead: false,
            },
        );
        Ok(())
    }

    fn read_game(&mut self, token: Token) -> io::Result<()> {
        if self.drain_game(token) {
            // the worker exits right after reporting its result
            self.finish_game(token);
        }
        Ok(())
    }

    /// Reads everything the worker wrote so far and relays the complete lines.
    /// Return true when pipe reach EOF (worker exited).
    fn drain_game(&mut self, token: Token) -> bool {
        let mut buf = [0u8; 8192];
        let mut eof = false;

        if let Some(game) = self.ongoing_games.get_mut(&token) {
            loop {
                match game.res_pipe.read(&mut buf) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) => game.child_buf.extend_from_slice(&buf[..n]),
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => {
                        eof = true;
                        break;
                    }
                }
            }
        }

        self.relay_game_lines(token);
        eof
    }

    fn relay_game_lines(&mut self, token: Token) {
        let mut lines = Vec::new();
        if let Some(game) = self.ongoing_games.get_mut(&token) {
            while let Some(line) = take_line(&mut game.child_buf) {
                lines.push(line);
            }
        }

        for line in lines {
            let Some((prefix, payload)) = line.split_once(' ') else {
                continue;
            };
            match prefix {
                "p0" | "p1" => {
                    let index = if prefix == "p0" { 0 } else { 1 };
                    let Some(game) = self.ongoing_games.get(&token) else {
                        return;
                    };
                    let (client_token, dead) = if index == 0 {
                        (game.p1, game.p1_dead)
                    } else {
                        (game.p2, game.p2_dead)
                    };
                    if dead {
                        continue;
                    }
                    let mut msg = String::with_capacity(payload.len() + 1);
                    msg.push_str(payload);
                    msg.push('\n');
                    self.send_to_client(client_token, &msg);
                }
                "RESULT" => {
                    let mut words = payload.split_whitespace();
                    let (Some(p0), Some(p1)) = (words.next(), words.next()) else {
                        continue;
                    };
                    let (Some(p0), Some(p1)) = (parse_game_result(p0), parse_game_result(p1))
                    else {
                        continue;
                    };
                    if let Some(game) = self.ongoing_games.get_mut(&token) {
                        game.result = Some([p0, p1]);
                    }
                }
                _ => {}
            }
        }
    }

    fn finish_game(&mut self, token: Token) {
        // drain to get final result
        self.drain_game(token);

        let Some(mut game) = self.ongoing_games.remove(&token) else {
            return;
        };

        // wait for worker to exit
        let _ = game.proc_handle.wait();

        if let Some(result) = game.result {
            let usernames = [game.names[0].as_str(), game.names[1].as_str()];
            let _ = self.leaderboard.update(usernames, result);
        }

        for client_token in [game.p1, game.p2] {
            if let Some(client) = self.current_clients.get_mut(&client_token) {
                client.status = ClientStatus::Idle;
                client.game = None;
            }
        }
        for name in &game.names {
            self.in_game.remove(name);
        }
    }
}

fn flush_out(client: &mut ConnectedClient) -> io::Result<()> {
    let mut written = 0usize;
    while written < client.out_buf.len() {
        match client.comm.write(&client.out_buf[written..]) {
            Ok(0) => return Err(io::Error::from(ErrorKind::WriteZero)),
            Ok(n) => written += n,
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    if written > 0 {
        client.out_buf.drain(..written);
    }
    Ok(())
}

fn flush_to_child(game: &mut GameInfo) -> io::Result<()> {
    let mut written = 0usize;
    while written < game.to_child.len() {
        let result = {
            let mut writer: &PipeSender = &game.cmd_pipe;
            writer.write(&game.to_child[written..])
        };
        match result {
            Ok(0) => return Err(io::Error::from(ErrorKind::WriteZero)),
            Ok(n) => written += n,
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    if written > 0 {
        game.to_child.drain(..written);
    }
    Ok(())
}

/// Remove the first `\n` terminated line from `buf`
pub fn take_line(buf: &mut Vec<u8>) -> Option<String> {
    let index = buf.iter().position(|byte| *byte == b'\n')?;
    let line: Vec<u8> = buf.drain(..=index).collect();
    let text = String::from_utf8_lossy(&line);
    Some(text.trim_end_matches(['\r', '\n']).to_owned())
}

fn parse_game_result(word: &str) -> Option<GameResult> {
    match word.to_ascii_lowercase().as_str() {
        "win" => Some(GameResult::Win),
        "loss" => Some(GameResult::Loss),
        "draw" => Some(GameResult::Draw),
        _ => None,
    }
}

/// Writes a whole line into a non-blocking pipe.
fn write_line(output: &PipeSender, line: &str) -> io::Result<()> {
    let bytes = line.as_bytes();
    let mut written = 0usize;
    while written < bytes.len() {
        let result = {
            let mut writer: &PipeSender = output;
            writer.write(&bytes[written..])
        };
        match result {
            Ok(0) => return Err(io::Error::from(ErrorKind::WriteZero)),
            Ok(n) => written += n,
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_micros(100));
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Child (game worker) process

/// Sends one player's lines into the gateway pipe as "p<idx> <line>"
struct PlayerSender {
    out: Rc<PipeSender>,
    player: usize,
}

impl NonBlockingSender for PlayerSender {
    fn send(&self, msg: String) -> Result<(), ProtocolError> {
        let mut line = String::with_capacity(msg.len() + 4);
        line.push_str(if self.player == 0 { "p0 " } else { "p1 " });
        line.push_str(&msg);

        write_line(&self.out, &line).map_err(|_| ProtocolError::ServerSendingMsgError)
    }
}

/// Reads one player's queue
struct PlayerReceiver {
    inbox: Rc<RefCell<VecDeque<String>>>,
    closed: Rc<Cell<bool>>,
}

impl NonBlockingReceiver for PlayerReceiver {
    fn try_recv(&mut self) -> Result<Option<String>, ProtocolError> {
        if self.closed.get() {
            return Err(ProtocolError::ServerReceivingMsgError);
        }
        Ok(self.inbox.borrow_mut().pop_front())
    }
}

struct WorkerLink {
    input: PipeReceiver,
    output: Rc<PipeSender>,
    in_buf: Vec<u8>,
    inbox: [Rc<RefCell<VecDeque<String>>>; 2],
    closed: [Rc<Cell<bool>>; 2],
}

impl WorkerLink {
    fn new() -> Result<Self, String> {
        let stdin_fd = std::io::stdin()
            .as_fd()
            .try_clone_to_owned()
            .map_err(|err| format!("cannot duplicate stdin: {err}"))?;
        let stdout_fd = std::io::stdout()
            .as_fd()
            .try_clone_to_owned()
            .map_err(|err| format!("cannot duplicate stdout: {err}"))?;

        let input = PipeReceiver::from(stdin_fd);
        let output = Rc::new(PipeSender::from(stdout_fd));
        input
            .set_nonblocking(true)
            .map_err(|err| format!("cannot set stdin non-blocking: {err}"))?;
        output
            .set_nonblocking(true)
            .map_err(|err| format!("cannot set stdout non-blocking: {err}"))?;

        Ok(Self {
            input,
            output,
            in_buf: Vec::new(),
            inbox: [
                Rc::new(RefCell::new(VecDeque::new())),
                Rc::new(RefCell::new(VecDeque::new())),
            ],
            closed: [Rc::new(Cell::new(false)), Rc::new(Cell::new(false))],
        })
    }

    /// Drain the gateway pipe into the per-player input queues
    fn pump(&mut self) -> io::Result<()> {
        let mut buf = [0u8; 8192];
        loop {
            match self.input.read(&mut buf) {
                Ok(0) => {
                    // gateway closed the pipe
                    self.closed[0].set(true);
                    self.closed[1].set(true);
                    break;
                }
                Ok(n) => self.in_buf.extend_from_slice(&buf[..n]),
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }

        while let Some(line) = take_line(&mut self.in_buf) {
            let Some((prefix, payload)) = line.split_once(' ') else {
                continue;
            };
            let index = match prefix {
                "p0" => 0,
                "p1" => 1,
                _ => continue,
            };
            if payload == "QUIT" {
                self.closed[index].set(true);
            } else {
                let mut msg = String::with_capacity(payload.len() + 1);
                msg.push_str(payload);
                msg.push('\n');
                self.inbox[index].borrow_mut().push_back(msg);
            }
        }
        Ok(())
    }

    fn send_result(&self, result: &MatchResult) -> io::Result<()> {
        write_line(
            &self.output,
            &format!("RESULT {} {}\n", result.p1_result, result.p2_result),
        )
    }
}

/// Runs one game session in a child process of the multi-process server.
pub fn run_worker(args: &[String]) -> Result<(), String> {
    let (config, names) = parse_worker_args(args)?;
    if !config.resources.join("config.json").is_file() {
        return Err(format!(
            "invalid resources directory `{}`: missing config.json",
            config.resources.display()
        ));
    }
    set_resources_dir(config.resources.clone());

    let mut link = WorkerLink::new()?;
    let p1 = ServerConn::new(
        names[0].clone(),
        PlayerSender {
            out: Rc::clone(&link.output),
            player: 0,
        },
        PlayerReceiver {
            inbox: Rc::clone(&link.inbox[0]),
            closed: Rc::clone(&link.closed[0]),
        },
    );
    let p2 = ServerConn::new(
        names[1].clone(),
        PlayerSender {
            out: Rc::clone(&link.output),
            player: 1,
        },
        PlayerReceiver {
            inbox: Rc::clone(&link.inbox[1]),
            closed: Rc::clone(&link.closed[1]),
        },
    );
    let mut game_match = GameMatch::new(p1, p2, &config);

    let mut poll = Poll::new().map_err(|err| format!("cannot create poll: {err}"))?;
    poll.registry()
        .register(&mut link.input, WORKER_INPUT, Interest::READABLE)
        .map_err(|err| format!("cannot register stdin: {err}"))?;
    let mut events = Events::with_capacity(8);

    if game_match.init().is_err() {
        return Ok(());
    }

    let interval = Duration::from_nanos(1_000_000_000 / TICK_RATE);
    let mut next = Instant::now() + interval;

    loop {
        let timeout = next.saturating_duration_since(Instant::now());
        poll.poll(&mut events, Some(timeout))
            .map_err(|err| format!("poll failed: {err}"))?;

        if events.iter().any(|event| event.token() == WORKER_INPUT) {
            link.pump()
                .map_err(|err| format!("cannot read gateway pipe: {err}"))?;
        }

        if Instant::now() < next {
            continue;
        }

        match game_match.tick() {
            // game still going: next tick one interval after the previous one
            Ok(None) => next += interval,
            Ok(Some(result)) => {
                game_match.write_outputs();
                let _ = link.send_result(&result);
                break;
            }
            // both connections are gone
            Err(_) => break,
        }
    }

    Ok(())
}

fn parse_worker_args(args: &[String]) -> Result<(ServerConfig, [String; 2]), String> {
    let mut config = ServerConfig::default();
    let mut names: [Option<String>; 2] = [None, None];

    let mut args = args.iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--resources" => config.resources = PathBuf::from(next_value(&mut args, flag)?),
            "--trace-dir" => config.trace_dir = Some(PathBuf::from(next_value(&mut args, flag)?)),
            "--tick-stats" => {
                config.tick_stats_dir = Some(PathBuf::from(next_value(&mut args, flag)?));
            }
            "--max-game-ticks" => {
                let value = next_value(&mut args, flag)?;
                config.max_game_ticks = value
                    .parse()
                    .map_err(|_| format!("invalid tick count `{value}`"))?;
            }
            "--p0" => names[0] = Some(next_value(&mut args, flag)?),
            "--p1" => names[1] = Some(next_value(&mut args, flag)?),
            other => return Err(format!("unknown worker option `{other}`")),
        }
    }

    let [Some(p0), Some(p1)] = names else {
        return Err("missing `--p0 <username>` or `--p1 <username>`".to_owned());
    };
    Ok((config, [p0, p1]))
}

fn next_value(args: &mut std::slice::Iter<'_, String>, flag: &str) -> Result<String, String> {
    args.next()
        .cloned()
        .ok_or_else(|| format!("missing value for `{flag}`"))
}
