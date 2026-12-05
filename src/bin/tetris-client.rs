use std::{env, process::ExitCode};

use p6_network_tetris::cli::{CliRole, run_cli};

/// tetris-client --server <host:port> register|leaderboard|matchmake ...
fn main() -> ExitCode {
    run_cli(CliRole::Client, env::args().skip(1).collect())
}
