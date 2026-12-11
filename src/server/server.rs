use std::{fmt::Display, path::PathBuf, str::FromStr};

use crate::{
    bot::bot::TetrisAction,
    client::client::GameResult,
    server::{protocol::ProtocolError, server_async::AsyncServer},
};

// const MAX_MESSAGES: usize = 3;
pub const TICK_RATE: u64 = 60; // 60 ticks / sec
pub const LOCAL_ADDR: &str = "127.0.0.1:1234";

/// Usernames are 1 to 32 ASCII characters. Spaces cannot appear because
/// protocol fields are separated by a single space.
pub fn valid_username(username: &str) -> bool {
    (1..=32).contains(&username.len()) && username.bytes().all(|b| b.is_ascii_graphic())
}

/// Concurrency model, select with '--mode'.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerMode {
    MultiProcess,
    Threads,
    Async,
}

impl FromStr for ServerMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "multi-process" => Ok(Self::MultiProcess),
            "threads" | "threaded" => Ok(Self::Threads),
            "async" => Ok(Self::Async),
            other => Err(format!(
                "unknown server mode `{other}` (expected multi-process, threads or async)"
            )),
        }
    }
}

impl Display for ServerMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MultiProcess => write!(f, "multi-process"),
            Self::Threads => write!(f, "threads"),
            Self::Async => write!(f, "async"),
        }
    }
}

/// CLI flags `--resources`, `--port`, `--trace-dir`, `--tick-stats` and `--max-game-ticks`.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub addr: String,
    /// Directory holding game files.
    pub resources: PathBuf,
    pub trace_dir: Option<PathBuf>,
    pub tick_stats_dir: Option<PathBuf>,
    pub max_game_ticks: u32,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            addr: LOCAL_ADDR.to_owned(),
            resources: PathBuf::from("resources"),
            trace_dir: None,
            tick_stats_dir: None,
            max_game_ticks: 18_000,
        }
    }
}

impl ServerConfig {
    pub fn with_port(mut self, port: u16) -> Self {
        self.addr = format!("0.0.0.0:{}", port);
        self
    }
}

impl ServerMode {
    /// Launches server by `--mode`.
    pub async fn launch(self, config: ServerConfig) -> Result<(), String> {
        match self {
            Self::Async => {
                AsyncServer::with_config(config).launch().await;
                Ok(())
            }
            Self::Threads | Self::MultiProcess => Err(format!(
                "--mode {} is not implemented yet (only `async` is available)",
                self
            )),
        }
    }
}

pub enum ServerCmd {
    Queuing,
    GameStart {
        player: u8, // can only be 0 or 1
        seed: u64,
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
        // cannot use to_ascii_lowercase(), it will change username
        // let s = s.to_ascii_lowercase();
        let mut s = s.trim().split_whitespace();
        let Some(cmd) = s.next() else {
            return Err(Self::Err::ParseServerCmdError);
        };

        match cmd.to_ascii_lowercase().as_str() {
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
                if let Ok(seed) = seed.parse::<u64>() {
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
            "gameover" => match s.next() {
                Some(result) => match result.to_ascii_lowercase().as_str() {
                    "win" => Ok(Self::GameOver(GameResult::Win)),
                    "loss" => Ok(Self::GameOver(GameResult::Loss)),
                    "draw" => Ok(Self::GameOver(GameResult::Draw)),
                    _ => Err(Self::Err::ParseServerCmdError),
                },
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
            }
            _ => Err(Self::Err::ParseServerCmdError),
        }
    }
}

/// auto implement .to_string()
impl Display for ServerCmd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Queuing => write!(f, "QUEUING\n"),
            Self::GameStart { player, seed } => write!(f, "GAME_START {} {}\n", player, seed),
            Self::GameOver(result) => write!(f, "GAMEOVER {}\n", result.to_string()),
            Self::Frame {
                frame,
                p1_action,
                p2_action,
            } => write!(f, "FRAME {} {} {}\n", frame, p1_action, p2_action),
            Self::RegisterSuccess => write!(f, "OK\n"),
            Self::Rejected => write!(f, "ERR\n"),
            Self::Leaderboard(n) => write!(f, "LEADERBOARD {}\n", n),
        }
    }
}
