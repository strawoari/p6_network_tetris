// tetris-server --resources <dir> --port <port> --mode <multi-process|threads|async>
//               --trace-dir <dir> --max-game-ticks <n>
//
// tetris-client --server <host:port> register --username <name>
// tetris-client --server <host:port> leaderboard
// tetris-client --server <host:port> matchmake --username <name> --resources <dir>

use std::{fs, path::Path, path::PathBuf, process::ExitCode, time::Duration};

use crate::{
    bot::bot::{MultiBot, MultiPlayerBot},
    client::client::{Client, ClientCmd},
    game::setting::set_resources_dir,
    server::{
        server::{ServerCmd, ServerConfig, ServerMode, valid_username},
        server_multiprocess::{MultiProcessServer, run_worker},
        server_multithreaded::MultiThreadedServer,
    },
};

pub const DEFAULT_PORT: u16 = 1234;
pub const DEFAULT_RESOURCES_DIR: &str = "resources";

const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// Which program CLI is running
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliRole {
    Server,
    Client,
}

/// Parsed `tetris-client` arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct ClientArgs {
    pub server: String,
    pub resources: PathBuf,
    pub command: ClientCmd,
}

/// Entry point shared by `src/bin/*.rs` and the multiplexer in `main.rs`.
pub fn run_cli(role: CliRole, args: Vec<String>) -> ExitCode {
    let result = match role {
        CliRole::Server => {
            // game worker tag
            if args.first().is_some_and(|arg| arg == "--game-worker") {
                run_worker(&args[1..])
            } else {
                parse_server_args(args).and_then(|(mode, config)| run_server(mode, config))
            }
        }
        CliRole::Client => parse_client_args(args).and_then(run_client_blocking),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Parses `tetris-server` flags for server config.
pub fn parse_server_args(args: Vec<String>) -> Result<(ServerMode, ServerConfig), String> {
    let mut mode = ServerMode::Async;
    let mut config = ServerConfig::default().with_port(DEFAULT_PORT);

    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = split_flag(&arg);
        match flag {
            "--resources" => config.resources = PathBuf::from(take_value(flag, inline, &mut args)?),
            "--port" => {
                let value = take_value(flag, inline, &mut args)?;
                let port = value
                    .parse::<u16>()
                    .map_err(|_| format!("invalid port `{value}`"))?;
                config = config.with_port(port);
            }
            "--mode" => mode = take_value(flag, inline, &mut args)?.parse()?,
            "--trace-dir" => {
                config.trace_dir = Some(PathBuf::from(take_value(flag, inline, &mut args)?))
            }
            "--tick-stats" => {
                config.tick_stats_dir = Some(PathBuf::from(take_value(flag, inline, &mut args)?))
            }
            "--max-game-ticks" => {
                let value = take_value(flag, inline, &mut args)?;
                config.max_game_ticks = value
                    .parse::<u32>()
                    .map_err(|_| format!("invalid tick count `{value}`"))?;
            }
            other => return Err(format!("unknown option `{other}`\n")),
        }
    }

    Ok((mode, config))
}

pub fn parse_client_args(args: Vec<String>) -> Result<ClientArgs, String> {
    let mut server: Option<String> = None;
    let mut resources = PathBuf::from(DEFAULT_RESOURCES_DIR);
    let mut username: Option<String> = None;
    let mut command: Option<String> = None;

    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = split_flag(&arg);
        match flag {
            "--server" => server = Some(take_value(flag, inline, &mut args)?),
            "--resources" => resources = PathBuf::from(take_value(flag, inline, &mut args)?),
            "--username" => username = Some(take_value(flag, inline, &mut args)?),
            other if !other.starts_with('-') => {
                if command.is_some() {
                    return Err(format!("unexpected argument `{other}`\n"));
                }
                command = Some(other.to_owned());
            }
            other => return Err(format!("unknown option `{other}`\n")),
        }
    }

    let Some(server) = server else {
        return Err(format!("missing `--server <host:port>`\n"));
    };
    let Some(command) = command else {
        return Err(format!(
            "missing command (register, leaderboard or matchmake)\n"
        ));
    };

    // Build the canonical wire line and reuse the client's own parser.
    let line = match command.as_str() {
        "register" => format!("register {}", require_username(username)?),
        "matchmake" | "match-make" => format!("matchmake {}", require_username(username)?),
        "leaderboard" => command.clone(),
        other => {
            return Err(format!(
                "unknown command `{other}` (expected register, leaderboard or matchmake)"
            ));
        }
    };
    let command = line
        .parse::<ClientCmd>()
        .map_err(|_| format!("cannot parse `{line}` as a client command"))?;

    Ok(ClientArgs {
        server,
        resources,
        command,
    })
}

fn run_server(mode: ServerMode, config: ServerConfig) -> Result<(), String> {
    ensure_resources_dir(&config.resources)?;
    set_resources_dir(config.resources.clone());

    // Create the output dirs up front so game sessions never have to check.
    for dir in [&config.trace_dir, &config.tick_stats_dir]
        .into_iter()
        .flatten()
    {
        fs::create_dir_all(dir)
            .map_err(|err| format!("cannot create directory `{}`: {err}", dir.display()))?;
    }

    eprintln!(
        "tetris-server: mode={} addr={} resources={} max_game_ticks={}",
        mode,
        config.addr,
        config.resources.display(),
        config.max_game_ticks,
    );

    match mode {
        ServerMode::MultiProcess => MultiProcessServer::with_config(config)
            .map_err(|err| format!("cannot start multi-process server: {err}"))?
            .launch()
            .map_err(|err| format!("multi-process server failed: {err}")),

        ServerMode::Threads => {
            let addr = config.addr.clone();
            MultiThreadedServer::with_config(config).launch();
            // launch() return only when error occurs when binding listener
            Err(format!(
                "threaded server stopped: could not listen on {addr}"
            ))
        }

        ServerMode::Async => {
            let runtime = tokio::runtime::Runtime::new()
                .map_err(|err| format!("cannot start async runtime: {err}"))?;
            runtime.block_on(mode.launch(config))
        }
    }
}

fn run_client_blocking(args: ClientArgs) -> Result<(), String> {
    if matches!(args.command, ClientCmd::MatchMake(_)) {
        ensure_resources_dir(&args.resources)?;
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| format!("cannot start async runtime: {err}"))?;
    runtime.block_on(run_client(args))
}

async fn run_client(args: ClientArgs) -> Result<(), String> {
    let username = match &args.command {
        ClientCmd::Register(username) | ClientCmd::MatchMake(username) => username.clone(),
        _ => String::new(),
    };
    let mut client = Client::register(&args.server, &username)
        .await
        .map_err(|err| format!("cannot connect to {}: {err}", args.server))?;

    match args.command {
        ClientCmd::Register(username) => {
            send_cmd(&mut client, &ClientCmd::Register(username)).await?;
            let reply = recv_reply(&mut client).await?;
            println!("{reply}");
            match parse_reply(&reply)? {
                ServerCmd::RegisterSuccess => Ok(()),
                ServerCmd::Rejected => Err("server rejected the registration".to_owned()),
                _ => Err(format!("unexpected reply to REGISTER: `{reply}`")),
            }
        }
        ClientCmd::Leaderboard => {
            send_cmd(&mut client, &ClientCmd::Leaderboard).await?;

            // The reply may pack `LEADERBOARD <n>` and the n rows into one
            // message, so read it as a stream of lines.
            let mut lines = LineReader::new(&mut client);
            let header = lines.next_line().await?;
            let count = match parse_reply(&header)? {
                ServerCmd::Leaderboard(count) => count,
                _ => return Err(format!("unexpected leaderboard reply `{header}`")),
            };
            println!("{header}");
            for rank in 0..count {
                let line = lines
                    .next_line()
                    .await
                    .map_err(|err| format!("cannot read leaderboard line {}: {err}", rank + 1))?;
                println!("{line}");
            }
            Ok(())
        }
        ClientCmd::MatchMake(username) => {
            // The server matchmakes bots by username, so register first.
            // `ERR` here usually means the name is already registered.
            send_cmd(&mut client, &ClientCmd::Register(username.clone())).await?;
            let reply = recv_reply(&mut client).await?;
            if matches!(parse_reply(&reply)?, ServerCmd::Rejected) {
                eprintln!("note: REGISTER replied ERR (username may already be registered)");
            }

            // Bot is built on GAME_START so it can use the server's seed.
            let resources = args.resources.clone();

            send_cmd(&mut client, &ClientCmd::MatchMake(username.clone())).await?;
            eprintln!("queuing for a game as {username}...");

            let connection = client
                .matchmake()
                .map_err(|err| format!("matchmaking failed: {err}"))?;
            let result = connection
                .play(|seed| MultiBot::new_with_seed(&resources, seed))
                .await
                .map_err(|err| format!("game session failed: {err}"))?;
            println!("GAME_OVER {result}");
            Ok(())
        }
        ClientCmd::Input(_) => Err(
            "INPUT is only valid during a game and cannot be issued from the command line"
                .to_owned(),
        ),
    }
}

async fn send_cmd(client: &mut Client, cmd: &ClientCmd) -> Result<(), String> {
    client
        .send_line(&cmd.to_string())
        .await
        .map_err(|err| format!("cannot send request to the server: {err}"))
}

async fn recv_reply(client: &mut Client) -> Result<String, String> {
    match tokio::time::timeout(REPLY_TIMEOUT, client.recv_line()).await {
        Ok(Ok(line)) => Ok(line.trim_end_matches(['\r', '\n']).to_owned()),
        Ok(Err(err)) => Err(format!(
            "connection error while waiting for the server: {err}"
        )),
        Err(_) => Err("timed out waiting for the server".to_owned()),
    }
}

/// Parses one reply line with the server's own protocol parser.
fn parse_reply(line: &str) -> Result<ServerCmd, String> {
    line.parse::<ServerCmd>()
        .map_err(|_| format!("malformed server reply `{line}`"))
}

/// Yields the server's reply as protocol lines. A single message may contain
/// several lines (e.g. the leaderboard reply), and a message boundary also
/// terminates a line, so both framings are accepted.
struct LineReader<'a> {
    client: &'a mut Client,
    buffer: String,
}

impl<'a> LineReader<'a> {
    fn new(client: &'a mut Client) -> Self {
        Self {
            client,
            buffer: String::new(),
        }
    }

    async fn next_line(&mut self) -> Result<String, String> {
        loop {
            if let Some(index) = self.buffer.find('\n') {
                let line = self.buffer[..index].trim_end_matches('\r').to_owned();
                self.buffer.drain(..=index);
                return Ok(line);
            }

            let message = match tokio::time::timeout(REPLY_TIMEOUT, self.client.recv_line()).await {
                Ok(Ok(message)) => message,
                Ok(Err(err)) => {
                    return Err(format!(
                        "connection error while waiting for the server: {err}"
                    ));
                }
                Err(_) => return Err("timed out waiting for the server".to_owned()),
            };

            self.buffer.push_str(&message);
            if !self.buffer.ends_with('\n') {
                self.buffer.push('\n');
            }
        }
    }
}

fn ensure_resources_dir(dir: &Path) -> Result<(), String> {
    let config = dir.join("config.json");
    if config.is_file() {
        Ok(())
    } else {
        Err(format!(
            "invalid resources directory `{}`: missing config.json",
            dir.display()
        ))
    }
}

fn require_username(username: Option<String>) -> Result<String, String> {
    let Some(username) = username else {
        return Err(format!("missing `--username <name>`\n"));
    };
    validate_username(&username)?;
    Ok(username)
}

fn validate_username(username: &str) -> Result<(), String> {
    if valid_username(username) {
        Ok(())
    } else {
        Err(format!(
            "invalid username `{username}`: must be 1 to 32 ASCII characters without spaces"
        ))
    }
}

/// Splits `--flag=value` into `("--flag", Some("value"))`; other args unchanged.
fn split_flag(arg: &str) -> (&str, Option<String>) {
    match arg.split_once('=') {
        Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
        _ => (arg, None),
    }
}

/// Returns the inline value of `--flag=value`, otherwise the next argument.
fn take_value(
    flag: &str,
    inline: Option<String>,
    args: &mut impl Iterator<Item = String>,
) -> Result<String, String> {
    inline
        .or_else(|| args.next())
        .ok_or_else(|| format!("missing value for `{flag}`"))
}
