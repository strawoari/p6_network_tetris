use std::{env, process::ExitCode};

use p6_network_tetris::cli::{CliRole, run_cli};

/// tetris-server --resources <dir> --port <port> --mode <mode> ...
fn main() -> ExitCode {
    run_cli(CliRole::Server, env::args().skip(1).collect())
}
