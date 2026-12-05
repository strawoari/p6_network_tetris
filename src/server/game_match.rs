use std::str::FromStr;

use crate::{
    client::client::{ClientCmd, GameResult},
    game::{
        bag_randomizer::seed_from_u64, multiplayer::MultiplayerManager, tetromino::TetrisAction,
    },
    server::{
        protocol::{NonBlockingReceiver, NonBlockingSender, ProtocolError},
        server::ServerCmd,
        server_conn::ServerConn,
    },
};

pub struct MatchResult {
    pub p1_username: String,
    pub p2_username: String,
    pub p1_result: GameResult,
    pub p2_result: GameResult,
}

/// Two connections playing it plus the seed.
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
}

impl<S, R> GameMatch<S, R>
where
    S: NonBlockingSender,
    R: NonBlockingReceiver,
{
    pub fn new(p1: ServerConn<S, R>, p2: ServerConn<S, R>) -> Self {
        // randomly generate a u64 seed
        let seed = rand::random::<u64>();

        let manager = MultiplayerManager::new(seed_from_u64(seed));

        Self {
            manager,
            p1,
            p2,
            seed,
            frame: 0,
        }
    }

    pub fn init(&self) -> Result<(), ProtocolError> {
        // send game-start message and u64 seed to clients
        // clients will transform the u64 seed into [u8; 16]
        self.p1.send_line(
            ServerCmd::GameStart {
                player: 0,
                seed: self.seed,
            }
            .to_string(),
        )?;
        self.p2.send_line(
            ServerCmd::GameStart {
                player: 1,
                seed: self.seed,
            }
            .to_string(),
        )?;
        Ok(())
    }

    /// Return Err(ProtocolError::ConnectionError) if connection error
    /// Return Ok(None) if game is going on
    /// Return Ok(MatchResult) is game ends
    pub fn tick(&mut self) -> Result<Option<MatchResult>, ProtocolError> {
        let mut p1_action = None;
        let mut p2_action = None;
        // try receive actions from clients
        if self.frame != 0 {
            for (player, action) in [&mut self.p1, &mut self.p2]
                .into_iter()
                .zip([&mut p1_action, &mut p2_action])
            {
                match player.try_recv()? {
                    Some(msg) => {
                        let cmd = ClientCmd::from_str(&msg)?;
                        match cmd {
                            ClientCmd::Input(act) => {
                                *action = Some(act);
                            }
                            _ => {
                                return Err(ProtocolError::ParseClientCmdError);
                            }
                        }
                    }
                    None => {
                        *action = None;
                    }
                }
            }
        }

        let p1_action = p1_action.unwrap_or(TetrisAction::E);
        let p2_action = p2_action.unwrap_or(TetrisAction::E);
        // send out actions
        let msg = ServerCmd::Frame {
            frame: self.frame,
            p1_action,
            p2_action,
        }
        .to_string();

        self.p1.send_line(msg.clone())?;
        self.p2.send_line(msg)?;

        // update board
        self.manager.tick(p1_action, p2_action);

        // deal with update result
        match self.manager.topped_out() {
            (false, false) => Ok(None),
            (true, false) => {
                // p1 loses, p2 wins
                self.p1
                    .send_line(ServerCmd::GameOver(GameResult::Lose).to_string())?;
                self.p2
                    .send_line(ServerCmd::GameOver(GameResult::Win).to_string())?;
                Ok(Some(MatchResult {
                    p1_username: self.p1.username().to_string(),
                    p2_username: self.p2.username().to_string(),
                    p1_result: GameResult::Lose,
                    p2_result: GameResult::Win,
                }))
            }
            (false, true) => {
                // p1 wins, p2 loses
                self.p1
                    .send_line(ServerCmd::GameOver(GameResult::Win).to_string())?;
                self.p2
                    .send_line(ServerCmd::GameOver(GameResult::Lose).to_string())?;
                Ok(Some(MatchResult {
                    p1_username: self.p1.username().to_string(),
                    p2_username: self.p2.username().to_string(),
                    p1_result: GameResult::Win,
                    p2_result: GameResult::Lose,
                }))
            }
            (true, true) => {
                // draw
                self.p1
                    .send_line(ServerCmd::GameOver(GameResult::Draw).to_string())?;
                self.p2
                    .send_line(ServerCmd::GameOver(GameResult::Draw).to_string())?;
                Ok(Some(MatchResult {
                    p1_username: self.p1.username().to_string(),
                    p2_username: self.p2.username().to_string(),
                    p1_result: GameResult::Draw,
                    p2_result: GameResult::Draw,
                }))
            }
        }
    }
}
