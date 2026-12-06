use std::{fs, path::PathBuf, str::FromStr, time::Instant};

use crate::{
    client::client::{ClientCmd, GameResult},
    game::{
        bag_randomizer::seed_from_u64, multiplayer::MultiplayerManager, tetromino::TetrisAction,
    },
    server::{
        protocol::{NonBlockingReceiver, NonBlockingSender, ProtocolError},
        server::{ServerCmd, ServerConfig, TICK_RATE},
        server_conn::ServerConn,
    },
};

pub struct MatchResult {
    pub p1_username: String,
    pub p2_username: String,
    pub p1_result: GameResult,
    pub p2_result: GameResult,
}

/// Two connections playing it plus game info.
pub struct GameMatch<S, R>
where
    S: NonBlockingSender,
    R: NonBlockingReceiver,
{
    manager: MultiplayerManager,
    p1: ServerConn<S, R>,
    p2: ServerConn<S, R>,
    seed: u64,
    frame: u32,
    max_game_ticks: u32,
    trace_dir: Option<PathBuf>,
    tick_stats_dir: Option<PathBuf>,
    /// Actions applied per tick
    actions: Vec<[TetrisAction; 2]>,
    /// Tick intervals. entry `i` belongs to tick `i + 1`.
    tick_intervals_us: Vec<u32>,
    last_tick: Option<Instant>,
}

impl<S, R> GameMatch<S, R>
where
    S: NonBlockingSender,
    R: NonBlockingReceiver,
{
    pub fn new(p1: ServerConn<S, R>, p2: ServerConn<S, R>, config: &ServerConfig) -> Self {
        // randomly generate a u64 seed
        let seed = rand::random::<u64>();

        let manager = MultiplayerManager::new(seed_from_u64(seed));

        Self {
            manager,
            p1,
            p2,
            seed,
            frame: 0,
            max_game_ticks: config.max_game_ticks,
            trace_dir: config.trace_dir.clone(),
            tick_stats_dir: config.tick_stats_dir.clone(),
            actions: Vec::new(),
            tick_intervals_us: Vec::new(),
            last_tick: None,
        }
    }

    pub fn usernames(&self) -> [&str; 2] {
        [self.p1.username(), self.p2.username()]
    }

    pub fn init(&self) -> Result<(), ProtocolError> {
        // send game-start message and u64 seed to clients
        // clients will transform the u64 seed into [u8; 16]
        let p1 = self.p1.send_line(
            ServerCmd::GameStart {
                player: 0,
                seed: self.seed,
            }
            .to_string(),
        );
        let p2 = self.p2.send_line(
            ServerCmd::GameStart {
                player: 1,
                seed: self.seed,
            }
            .to_string(),
        );

        match (p1.is_ok(), p2.is_ok()) {
            (true, true) => Ok(()),
            (true, false) => {
                // p2 is gone; let p1 know
                let _ = self
                    .p1
                    .send_line(ServerCmd::GameOver(GameResult::Win).to_string());
                Err(ProtocolError::ConnectionError)
            }
            (false, true) => {
                let _ = self
                    .p2
                    .send_line(ServerCmd::GameOver(GameResult::Win).to_string());
                Err(ProtocolError::ConnectionError)
            }
            (false, false) => Err(ProtocolError::ConnectionError),
        }
    }

    /// Return Ok(None) if the game is going on.
    /// Return Ok(Some(MatchResult)) if the game ends.
    /// Return Err(ConnectionError) if both connections are gone.
    pub fn tick(&mut self) -> Result<Option<MatchResult>, ProtocolError> {
        self.record_tick_start(Instant::now());

        let mut actions = [TetrisAction::E; 2];
        let mut disconnected = None;
        {
            let players: [&mut ServerConn<S, R>; 2] = [&mut self.p1, &mut self.p2];
            for (index, player) in players.into_iter().enumerate() {
                match Self::take_input(player) {
                    Ok(Some(action)) => actions[index] = action,
                    Ok(None) => {}
                    Err(_) => {
                        disconnected = Some(index);
                        break;
                    }
                }
            }
        }
        if let Some(loser) = disconnected {
            return Ok(Some(self.finish_disconnect(loser)));
        }

        // send out actions
        let msg = ServerCmd::Frame {
            frame: self.frame,
            p1_action: actions[0],
            p2_action: actions[1],
        }
        .to_string();

        if self.p1.send_line(msg.clone()).is_err() {
            return Ok(Some(self.finish_disconnect(0)));
        }
        if self.p2.send_line(msg).is_err() {
            return Ok(Some(self.finish_disconnect(1)));
        }

        self.manager.tick(actions[0], actions[1]);
        if self.trace_dir.is_some() {
            self.actions.push(actions);
        }
        self.frame = self.frame.saturating_add(1);

        if self.frame >= self.max_game_ticks {
            return Ok(Some(
                self.finish_with([GameResult::Draw, GameResult::Draw]),
            ));
        }

        match self.manager.topped_out() {
            (false, false) => Ok(None),
            (true, false) => Ok(Some(self.finish_with([GameResult::Lose, GameResult::Win]))),
            (false, true) => Ok(Some(self.finish_with([GameResult::Win, GameResult::Lose]))),
            (true, true) => Ok(Some(self.finish_with([GameResult::Draw, GameResult::Draw]))),
        }
    }

    /// Write trace and tick statistics on call.
    pub fn write_outputs(&self) {
        self.write_trace();
        self.write_tick_stats();
    }

    // Take one action per player for this tick. 
    // Extra inputs and errors are discarded.
    fn take_input(player: &mut ServerConn<S, R>) -> Result<Option<TetrisAction>, ProtocolError> {
        let mut chosen = None;
        loop {
            match player.try_recv() {
                Ok(Some(msg)) => {
                    if chosen.is_none() {
                        if let Ok(ClientCmd::Input(action)) = ClientCmd::from_str(&msg) {
                            chosen = Some(action);
                        }
                    }
                }
                Ok(None) => return Ok(chosen),
                Err(err) => return Err(err),
            }
        }
    }

    fn record_tick_start(&mut self, now: Instant) {
        if self.tick_stats_dir.is_none() {
            return;
        }
        if let Some(last) = self.last_tick.replace(now) {
            let interval = now.duration_since(last).as_micros().min(u32::MAX as u128) as u32;
            self.tick_intervals_us.push(interval);
        }
    }

    fn finish_disconnect(&self, loser: usize) -> MatchResult {
        let results = if loser == 0 {
            [GameResult::Lose, GameResult::Win]
        } else {
            [GameResult::Win, GameResult::Lose]
        };
        self.finish_with(results)
    }

    fn finish_with(&self, results: [GameResult; 2]) -> MatchResult {
        let _ = self
            .p1
            .send_line(ServerCmd::GameOver(results[0]).to_string());
        let _ = self
            .p2
            .send_line(ServerCmd::GameOver(results[1]).to_string());
        MatchResult {
            p1_username: self.p1.username().to_owned(),
            p2_username: self.p2.username().to_owned(),
            p1_result: results[0],
            p2_result: results[1],
        }
    }

    fn game_id(&self) -> String {
        self.seed.to_string()
    }

    fn write_trace(&self) {
        let Some(dir) = &self.trace_dir else {
            return;
        };
        if self.actions.is_empty() {
            return;
        }

        let p1: String = self
            .actions
            .iter()
            .map(|actions| actions[0].to_string())
            .collect();
        let p2: String = self
            .actions
            .iter()
            .map(|actions| actions[1].to_string())
            .collect();

        let path = dir.join(format!("{}.txt", self.game_id()));
        if let Err(err) =
            fs::create_dir_all(dir).and_then(|_| fs::write(&path, format!("{p1}\n{p2}\n")))
        {
            eprintln!(
                "tetris-server: cannot write game trace `{}`: {err}",
                path.display()
            );
        }
    }

    fn write_tick_stats(&self) {
        let Some(dir) = &self.tick_stats_dir else {
            return;
        };
        if self.tick_intervals_us.is_empty() {
            return;
        }

        let mut out = String::new();
        let mut cumulative_us: u64 = 0;
        for (index, interval) in self.tick_intervals_us.iter().enumerate() {
            let tick = index as u64 + 1;
            cumulative_us += u64::from(*interval);
            let expected_us = tick * 1_000_000 / TICK_RATE;
            let lateness_us = cumulative_us as i64 - expected_us as i64;
            out.push_str(&format!("{tick} {interval} {lateness_us}\n"));
        }

        let path = dir.join(format!("{}.txt", self.game_id()));
        if let Err(err) = fs::create_dir_all(dir).and_then(|_| fs::write(&path, out)) {
            eprintln!(
                "tetris-server: cannot write tick stats `{}`: {err}",
                path.display()
            );
        }
    }
}
