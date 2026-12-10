use std::collections::HashMap;
use std::io::{ErrorKind, PipeReader, Read, Write};
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::time::Duration;

use mio::net::{TcpListener, TcpStream};
use mio::unix::SourceFd;
use mio::{Events, Interest, Poll, Token};

use crate::server::server::ServerConfig;

// token for listener stream to pass to poll
const LISTENER: Token = Token(0);

// connected client metadata for connected clients hashmap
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
}

// game info metadata for ongoing games
struct GameInfo {
    player_a: Token,
    player_b: Token,
    proc_handle: std::process::Child,
    res_pipe: std::io::PipeReader,
}

struct MultiProcServer {
    poll: Poll,
    listener: TcpListener,
    ongoing_games: HashMap<Token, GameInfo>,
    current_clients: HashMap<Token, ConnectedClient>,
    next_token: usize,
    config: ServerConfig,
}

impl MultiProcServer {
    pub fn new(config: ServerConfig) -> std::io::Result<Self> {
        let mut poll = Poll::new()?;
        let addr = config.addr.parse().expect("bad_address");

        let mut listener = TcpListener::bind(addr)?;

        // register main listener stream to poll
        poll.registry()
            .register(&mut listener, LISTENER, Interest::READABLE)?;

        Ok(Self {
            poll,
            listener,
            ongoing_games: HashMap::new(),
            current_clients: HashMap::new(),
            next_token: 1,
            config,
        })
    }

    pub fn run_server() {
        // block on poll
        // when poll wakes up handle the tokens that are ready
    }
}
