use std::sync::mpsc::{Receiver, Sender};

use crate::{bot::bot::TetrisAction, client::client::{ClientCmd, GameResult}};

pub enum ServerCmd {
    GameStart,
    GameOver(GameResult),
    Frame {
        frame: u32,
        p1_action: TetrisAction,
        p2_action: TetrisAction
    }
}

struct Server {
    rxs: [Receiver<ClientCmd>; 2],
    txs: [Sender<ServerCmd>; 2],
}
