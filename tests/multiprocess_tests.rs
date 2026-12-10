
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::PathBuf,
    str::FromStr,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use p6_network_tetris::client::client::GameResult;
use p6_network_tetris::server::server::{ServerCmd, ServerConfig};
use p6_network_tetris::server::server_multiprocess::{MultiProcessServer, take_line};

/// TCP client
struct TestClient {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl TestClient {
    fn connect(addr: &str) -> Self {
        let stream = TcpStream::connect(addr).expect("cannot connect to the server");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("cannot set read timeout");
        let writer = stream.try_clone().expect("cannot clone stream");
        Self {
            reader: BufReader::new(stream),
            writer,
        }
    }

    fn send(&mut self, line: &str) {
        self.writer.write_all(line.as_bytes()).expect("write");
        self.writer.write_all(b"\n").expect("write");
        self.writer.flush().expect("flush");
    }

    fn recv_line(&mut self) -> String {
        let mut line = String::new();
        let read = self.reader.read_line(&mut line).expect("read");
        assert!(read > 0, "server closed the connection");
        line.trim().to_owned()
    }

    fn recv_cmd(&mut self) -> ServerCmd {
        let line = self.recv_line();
        ServerCmd::from_str(&line).unwrap_or_else(|_| panic!("malformed server reply `{line}`"))
    }

    fn register(&mut self, username: &str) {
        self.send(&format!("REGISTER {username}"));
        assert_eq!(self.recv_line(), "OK", "REGISTER {username} was rejected");
    }

    fn matchmake(&mut self, username: &str) {
        self.send(&format!("MATCHMAKE {username}"));
        assert_eq!(self.recv_line(), "QUEUING");
    }
}

/// Starts a gateway on an temp port in a background thread and returns its address + trace directory.
fn start_server(max_game_ticks: u32) -> (String, PathBuf) {
    let traces = unique_path("traces");
    std::fs::create_dir_all(&traces).expect("cannot create trace dir");

    let mut config = ServerConfig::default();
    config.addr = "127.0.0.1:0".to_owned();
    config.max_game_ticks = max_game_ticks;
    config.trace_dir = Some(traces.clone());

    let server = MultiProcessServer::with_config(config)
        .expect("cannot start the multi-process server")
        .with_worker_exe(env!("CARGO_BIN_EXE_tetris-server"))
        .with_leaderboard_path(unique_path("leaderboard.txt"));

    let addr = server.local_addr().expect("no local addr").to_string();
    thread::spawn(move || {
        let mut server = server;
        let _ = server.launch();
    });
    (addr, traces)
}

fn unique_path(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock before epoch")
        .as_nanos();
    std::env::temp_dir().join(format!("tetris-mp-{tag}-{nanos}"))
}

fn play_to_the_end(client: &mut TestClient) -> GameResult {
    loop {
        match client.recv_cmd() {
            ServerCmd::Frame { .. } => client.send("INPUT E"),
            ServerCmd::GameOver(result) => return result,
            _ => panic!("unexpected server reply while playing"),
        }
    }
}

fn leaderboard_rows(client: &mut TestClient) -> Vec<String> {
    client.send("LEADERBOARD");
    let header = client.recv_line();
    let count = match ServerCmd::from_str(&header).expect("bad leaderboard header") {
        ServerCmd::Leaderboard(count) => count,
        _ => panic!("unexpected leaderboard reply `{header}`"),
    };
    (0..count).map(|_| client.recv_line()).collect()
}

#[test]
fn gateway_runs_a_full_game_end_to_end() {
    let (addr, trace_dir) = start_server(30);
    let mut alpha = TestClient::connect(&addr);
    let mut beta = TestClient::connect(&addr);

    alpha.register("alpha");
    beta.register("beta");
    assert_eq!(leaderboard_rows(&mut alpha).len(), 2);

    alpha.matchmake("alpha");
    beta.matchmake("beta");

    let (player_a, seed) = match alpha.recv_cmd() {
        ServerCmd::GameStart { player, seed } => (player, seed),
        _ => panic!("expected GAME_START"),
    };
    let player_b = match beta.recv_cmd() {
        ServerCmd::GameStart {
            player,
            seed: other,
        } => {
            assert_eq!(other, seed, "players must share the seed");
            player
        }
        _ => panic!("expected GAME_START"),
    };
    assert_ne!(player_a, player_b);
    assert!(player_a <= 1 && player_b <= 1);

    assert_eq!(play_to_the_end(&mut alpha), GameResult::Draw);
    assert_eq!(play_to_the_end(&mut beta), GameResult::Draw);

    let trace = trace_dir.join(format!("{seed}.txt"));
    wait_until(|| trace.is_file(), "game trace was not written");
    let trace = std::fs::read_to_string(&trace).expect("cannot read trace");
    assert_eq!(trace.lines().count(), 2, "trace needs one line per player");

    wait_until(
        || {
            let rows = leaderboard_rows(&mut alpha);
            rows.iter().all(|row| row.ends_with("0 0 1"))
        },
        "leaderboard did not record the draw",
    );
}

#[test]
fn disconnect_awards_a_win_to_the_opponent() {
    let (addr, _traces) = start_server(600);
    let mut alpha = TestClient::connect(&addr);
    let mut beta = TestClient::connect(&addr);

    alpha.register("alpha");
    beta.register("beta");
    alpha.matchmake("alpha");
    beta.matchmake("beta");

    assert!(matches!(alpha.recv_cmd(), ServerCmd::GameStart { .. }));
    assert!(matches!(beta.recv_cmd(), ServerCmd::GameStart { .. }));

    drop(alpha);

    assert_eq!(play_to_the_end(&mut beta), GameResult::Win);
}

fn wait_until(mut condition: impl FnMut() -> bool, message: &str) {
    for _ in 0..300 {
        if condition() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("{message}");
}

#[test]
fn line_buffer_waits_for_newline() {
    let mut buf = b"FRAME 1".to_vec();
    assert_eq!(take_line(&mut buf), None);
    buf.extend_from_slice(b" H E\nFRAME 2");
    assert_eq!(take_line(&mut buf).as_deref(), Some("FRAME 1 H E"));
    assert_eq!(take_line(&mut buf), None);
    buf.extend_from_slice(b" E E\r\n");
    assert_eq!(take_line(&mut buf).as_deref(), Some("FRAME 2 E E"));
    assert!(buf.is_empty());
}

#[test]
fn line_buffer_reads_several_lines() {
    let mut buf = b"RESULT win lose\n".to_vec();
    assert_eq!(take_line(&mut buf).as_deref(), Some("RESULT win lose"));
    assert!(buf.is_empty());
}
