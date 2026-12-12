use std::{
    env,
    sync::{
        Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use rand::{SeedableRng, rngs::SmallRng};
use rand_distr::Distribution;
use tokio::{
    io::{self, AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::Instant,
};

const MATCH_RATIO: f32 = 0.9;
const TEST_DURATION: Duration = Duration::from_mins(30);
/// Print sample messages every 30 s
const STATE_SAMPLE_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
enum SuperLightClientStatus {
    Idle = 0,
    Queuing = 1,
    InGame = 2,
}

// Use atomic, shared by all tasks
static STATE_COUNTS: [AtomicUsize; 3] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];
static SAMPLE_SUMS: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
static SAMPLE_TOTAL: AtomicU64 = AtomicU64::new(0);

/// Queue time of every game match
static QUEUE_TIMES_MS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// [wins, losses, draws] of each client (bot)
static RESULTS: Mutex<Vec<[u32; 3]>> = Mutex::new(Vec::new());
/// number of placement matches
const PLACEMENT_NUM: u32 = 5;

struct SuperLightClient {
    index: usize,
    queued_time: Option<Instant>,
    username: String,
    status: SuperLightClientStatus,
    tcp_stream: BufReader<TcpStream>,
    match_count: u32,
}

#[tokio::main]
async fn main() {
    let mut args = env::args().into_iter().skip(2);

    let Some(server_addr) = args.next() else {
        eprintln!(
            "Usage: load-generator --server <host:port> [N]. Where N is number of generated clients."
        );
        return;
    };
    let Some(client_count) = args.next() else {
        eprintln!(
            "Usage: load-generator --server <host:port> [N]. Where N is number of generated clients."
        );
        return;
    };
    let Ok(client_count) = client_count.parse::<usize>() else {
        eprintln!(
            "Usage: load-generator --server <host:port> [N]. Where N is number of generated clients."
        );
        return;
    };

    let start = Instant::now();
    let mut tasks = tokio::task::JoinSet::new();
    *RESULTS.lock().unwrap() = vec![[0; 3]; client_count];

    // gets results even uses ctrl-c
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            stop_early(start);
        }
    });
    tokio::spawn(async move {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            term.recv().await;
            stop_early(start);
        }
    });

    println!(
        "STATE,elapsed_seconds,idle,queuing,playing,idle_percentage,queuing_percentage,playing_percentage"
    );
    println!(
        "QUEUE,elapsed_seconds,games_started,queue_milliseconds_percentile_50,queue_milliseconds_percentile_95,queue_milliseconds_maximum"
    );
    let sampler = tokio::spawn(async move {
        let mut interval = tokio::time::interval(STATE_SAMPLE_INTERVAL);
        let mut queue_seen = 0;
        loop {
            interval.tick().await;

            // queue times
            let mut recent: Vec<u32> = {
                let all = QUEUE_TIMES_MS.lock().unwrap();
                let recent = all[queue_seen..].to_vec();
                queue_seen = all.len();
                recent
            };
            recent.sort_unstable();
            println!(
                "QUEUE,{:.0},{},{},{},{}",
                start.elapsed().as_secs_f64(),
                recent.len(),
                percentile(&recent, 0.50),
                percentile(&recent, 0.95),
                recent.last().copied().unwrap_or(0),
            );

            let counts = STATE_COUNTS.each_ref().map(|c| c.load(Ordering::Relaxed));
            let total: usize = counts.iter().sum();
            if total == 0 {
                continue;
            }
            for (sum, count) in SAMPLE_SUMS.iter().zip(counts) {
                sum.fetch_add(count as u64, Ordering::Relaxed);
            }
            SAMPLE_TOTAL.fetch_add(total as u64, Ordering::Relaxed);
            let percentage = |n: usize| 100.0 * n as f64 / total as f64;
            println!(
                "STATE,{:.0},{},{},{},{:.1},{:.1},{:.1}",
                start.elapsed().as_secs_f64(),
                counts[0],
                counts[1],
                counts[2],
                percentage(counts[0]),
                percentage(counts[1]),
                percentage(counts[2]),
            );
        }
    });

    for i in 0..client_count {
        let server_addr = server_addr.clone();
        tasks.spawn(async move {
            // prevent large amount of connections at same time
            tokio::time::sleep(Duration::from_millis(3 * i as u64)).await;

            let Ok(mut client) =
                SuperLightClient::new_with_name(&server_addr, Some(i.to_string()), i).await
            else {
                return Err(format!("client {i}: cannot connect"));
            };

            let outcome = tokio::time::timeout(TEST_DURATION, client.launch()).await;
            match outcome {
                Ok(Ok(())) => Ok(client.match_count),
                Ok(Err(e)) => Err(format!("client {i} ({}): {e}", client.username)),
                Err(_elapsed) => Ok(client.match_count),
            }
        });
    }

    let mut failed = 0;
    let mut game_matches = 0;
    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok(Ok(m)) => game_matches += m,
            Ok(Err(msg)) => {
                failed += 1;
                eprintln!("{msg}");
            }
            Err(e) => {
                failed += 1;
                eprintln!("task panicked: {e}");
            }
        }
    }

    sampler.abort();

    println!(
        "Launched {} clients, {} failed, {} matches in total, total time {:.1} s",
        client_count,
        failed,
        game_matches,
        start.elapsed().as_secs_f64()
    );

    show_result();
}

fn stop_early(start: Instant) {
    println!("Stopped early after {:.1} s", start.elapsed().as_secs_f64());
    show_result();
    std::process::exit(0);
}

fn percentile(sorted: &[u32], p: f64) -> u32 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn show_result() {
    let total = SAMPLE_TOTAL.load(Ordering::Relaxed).max(1) as f64;
    let avg = |i: usize| 100.0 * SAMPLE_SUMS[i].load(Ordering::Relaxed) as f64 / total;
    println!(
        "Idle {:.1}%, Queuing {:.1}%, Playing {:.1}%",
        avg(0),
        avg(1),
        avg(2),
    );

    let mut queue = QUEUE_TIMES_MS.lock().unwrap().clone();
    queue.sort_unstable();
    let mean = if queue.is_empty() {
        0.0
    } else {
        queue.iter().map(|&q| q as f64).sum::<f64>() / queue.len() as f64
    };
    println!("=== SUMMARY ===");
    // println!("Queue Count={}", queue.len());
    println!("Mean Queue Time (ms)={mean:.0}");
    println!(
        "p50 Queue Time (ms)={}",
        percentile(&queue, 0.50)
    );
    println!(
        "p95 Queue Time (ms)={}",
        percentile(&queue, 0.95)
    );
    println!(
        "p99 Queue Time (ms)={}",
        percentile(&queue, 0.99)
    );
    println!(
        "Max Queue Time (ms)={}",
        queue.last().copied().unwrap_or(0)
    );

    // fun: how close each bot's win rate is to 50%.
    // per bot: win rate = (wins + draws / 2) / games,
    //          balance  = 1 - 2 * |win rate - 0.5|   (1 = exactly 50%, 0 = always wins or always loses)
    // fun score = average balance over bots with at least PLACEMENT_NUM games
    let results = RESULTS.lock().unwrap();
    let (mut bots, mut balance_sum, mut games, mut draws) = (0u32, 0.0f64, 0u64, 0u64);
    for &[w, l, d] in results.iter() {
        let g = w + l + d;
        games += u64::from(g);
        draws += u64::from(d);
        if g < PLACEMENT_NUM {
            continue;
        }
        let win_rate = (w as f64 + d as f64 / 2.0) / g as f64;
        balance_sum += 1.0 - 2.0 * (win_rate - 0.5).abs();
        bots += 1;
    }
    println!("Games Played={games}"); // counted once per player
    println!(
        "Games per Bot={:.1}",
        games as f64 / results.len().max(1) as f64
    );
    println!(
        "Draw Percentage={:.1}",
        100.0 * draws as f64 / games.max(1) as f64
    );
    println!(
        "Fun Score={:.3}",
        if bots > 0 {
            balance_sum / bots as f64
        } else {
            0.0
        }
    );
}

impl SuperLightClient {
    // async fn new(server_addr: &str) -> Self {
    //     Self::new_with_name(server_addr, None).await.unwrap()
    // }

    async fn new_with_name(
        server_addr: &str,
        username: Option<String>,
        index: usize,
    ) -> Result<Self, ()> {
        let Ok(tcp_stream) = TcpStream::connect(server_addr).await else {
            eprintln!("Cannot connect");
            return Err(());
        };
        let _ = tcp_stream.set_nodelay(true);

        let tcp_stream = BufReader::new(tcp_stream);
        let username = match username {
            Some(name) => name,
            None => Self::random_name(),
        };

        // a connected bot starts out idle
        STATE_COUNTS[SuperLightClientStatus::Idle as usize].fetch_add(1, Ordering::Relaxed);
        Ok(Self {
            index,
            queued_time: None,
            username,
            status: SuperLightClientStatus::Idle,
            tcp_stream,
            match_count: 0,
        })
    }

    fn set_status(&mut self, status: SuperLightClientStatus) {
        STATE_COUNTS[self.status as usize].fetch_sub(1, Ordering::Relaxed);
        STATE_COUNTS[status as usize].fetch_add(1, Ordering::Relaxed);
        self.status = status;
    }

    fn random_name() -> String {
        rand::random::<u64>().to_string()
    }

    async fn send(&mut self, line: &str) -> io::Result<()> {
        self.tcp_stream
            .write_all(format!("{line}\n").as_bytes())
            .await
    }

    async fn read_msg(&mut self) -> io::Result<String> {
        let mut buf = String::new();
        if self.tcp_stream.read_line(&mut buf).await? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "server closed the connection",
            ));
        }
        // lowercase: the checks below compare against "ok", "queuing", "frame", ...
        Ok(buf.trim().to_ascii_lowercase())
    }

    async fn launch(&mut self) -> io::Result<()> {
        // register, if the name is taken, retry with a random one
        let mut username = self.username.clone();
        loop {
            self.send(&format!("REGISTER {username}")).await?;
            if self.read_msg().await? == "ok" {
                self.username = username;
                break;
            }
            username = Self::random_name();
        }

        // Normal rng cannot pass .await
        let mut rng = SmallRng::from_rng(&mut rand::rng());

        loop {
            match self.status {
                SuperLightClientStatus::Idle => {
                    if rand::random_range(0.0..1.0) < MATCH_RATIO {
                        // queue time starts when MATCHMAKE is sent
                        self.queued_time = Some(Instant::now());
                        self.send(&format!("MATCHMAKE {}", self.username)).await?;

                        // QUEUING or ERR
                        if self.read_msg().await?.starts_with("queuing") {
                            self.set_status(SuperLightClientStatus::Queuing);
                        } else {
                            self.queued_time = None; // rejected: no queue time
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    } else {
                        // "LEADERBOARD <n>" followed by exactly n lines
                        self.send("LEADERBOARD").await?;
                        let header = self.read_msg().await?;
                        let n = header
                            .split_whitespace()
                            .nth(1)
                            .and_then(|n| n.parse::<usize>().ok())
                            .unwrap_or(0);
                        for _ in 0..n {
                            self.read_msg().await?;
                        }
                    }
                }
                SuperLightClientStatus::Queuing | SuperLightClientStatus::InGame => {
                    let msg = self.read_msg().await?;
                    if msg.starts_with("game_start") || msg.starts_with("frame") {
                        if msg.starts_with("game_start") {
                            self.set_status(SuperLightClientStatus::InGame);
                            if let Some(queued_at) = self.queued_time.take() {
                                let ms =
                                    queued_at.elapsed().as_millis().min(u32::MAX as u128) as u32;
                                QUEUE_TIMES_MS.lock().unwrap().push(ms);
                            }
                        }
                        self.send(&format!("INPUT {}", Self::random_action()))
                            .await?;
                    } else if msg.starts_with("gameover") {
                        self.match_count += 1;
                        let slot = match msg.split_whitespace().nth(1) {
                            Some("win") => Some(0),
                            Some("loss") => Some(1),
                            Some("draw") => Some(2),
                            _ => None,
                        };
                        if let Some(slot) = slot {
                            if let Some(tally) = RESULTS.lock().unwrap().get_mut(self.index) {
                                tally[slot] += 1;
                            }
                        }
                        self.set_status(SuperLightClientStatus::Idle);
                        tokio::time::sleep(Self::random_sleep_time(&mut rng)).await;
                    } else {
                    }
                }
            }
        }
    }

    fn random_action() -> char {
        const ACTIONS: [char; 7] = ['C', 'W', 'L', 'R', 'D', 'H', 'E'];
        ACTIONS[rand::random_range(0..ACTIONS.len())]
    }

    /// A random sleep time follows Gaussian distribution
    fn random_sleep_time(rng: &mut SmallRng) -> Duration {
        let normal = rand_distr::Normal::new(50.0, 10.0).unwrap();
        let t = (normal.sample(rng) as u64).max(0);
        Duration::from_millis(t)
    }
}

impl Drop for SuperLightClient {
    fn drop(&mut self) {
        STATE_COUNTS[self.status as usize].fetch_sub(1, Ordering::Relaxed);
    }
}
