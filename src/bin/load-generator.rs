use std::{
    env,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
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
/// Print sample message every 30 s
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

struct SuperLightClient {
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

    println!("STATE,elapsed_s,idle,queuing,playing,idle_pct,queuing_pct,playing_pct");
    let sampler = tokio::spawn(async move {
        let mut interval = tokio::time::interval(STATE_SAMPLE_INTERVAL);
        loop {
            interval.tick().await;
            let counts = STATE_COUNTS.each_ref().map(|c| c.load(Ordering::Relaxed));
            let total: usize = counts.iter().sum();
            if total == 0 {
                continue;
            }
            for (sum, count) in SAMPLE_SUMS.iter().zip(counts) {
                sum.fetch_add(count as u64, Ordering::Relaxed);
            }
            SAMPLE_TOTAL.fetch_add(total as u64, Ordering::Relaxed);
            let pct = |n: usize| 100.0 * n as f64 / total as f64;
            println!(
                "STATE,{:.0},{},{},{},{:.1},{:.1},{:.1}",
                start.elapsed().as_secs_f64(),
                counts[0],
                counts[1],
                counts[2],
                pct(counts[0]),
                pct(counts[1]),
                pct(counts[2]),
            );
        }
    });

    for i in 0..client_count {
        let server_addr = server_addr.clone();
        tasks.spawn(async move {
            // prevent large amount of connections at same time
            tokio::time::sleep(Duration::from_millis(3 * i as u64)).await;

            let Ok(mut client) =
                SuperLightClient::new_with_name(&server_addr, Some(i.to_string())).await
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

    // Whole-run average share of bots in each state (over all samples).
    let total = SAMPLE_TOTAL.load(Ordering::Relaxed).max(1) as f64;
    let avg = |i: usize| 100.0 * SAMPLE_SUMS[i].load(Ordering::Relaxed) as f64 / total;
    println!(
        "Idle {:.1}%, Queuing {:.1}%, Playing {:.1}%",
        avg(0),
        avg(1),
        avg(2),
    );
}

impl SuperLightClient {
    // async fn new(server_addr: &str) -> Self {
    //     Self::new_with_name(server_addr, None).await.unwrap()
    // }

    async fn new_with_name(server_addr: &str, username: Option<String>) -> Result<Self, ()> {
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
                        self.send(&format!("MATCHMAKE {}", self.username)).await?;

                        // QUEUING or ERR
                        if self.read_msg().await?.starts_with("queuing") {
                            self.set_status(SuperLightClientStatus::Queuing);
                        } else {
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
                        }
                        self.send(&format!("INPUT {}", Self::random_action()))
                            .await?;
                    } else if msg.starts_with("gameover") {
                        self.match_count += 1;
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
