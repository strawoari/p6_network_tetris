use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};

use crate::bot::simulator::Simulator;
use crate::game::bag_randomizer::BagRandomizer;
use crate::game::board::Board;
use crate::game::manager::GameManager;
use crate::game::multiplayer::MultiplayerManager;
use crate::game::setting::{Settings, set_resources_dir};
use crate::game::tetromino::{Position, Rotation, Tetromino};

const NUM_WORKERS: usize = 8;
const COL_BUFFER: usize = 4;
const ROT_PLANS: [&[TetrisAction]; 4] = [
    &[],
    &[TetrisAction::C],
    &[TetrisAction::C, TetrisAction::C],
    &[TetrisAction::W],
];

pub type TetrominoType = crate::game::tetromino::TetrominoType;
pub type TetrisAction = crate::game::tetromino::TetrisAction;
pub type CellState = crate::game::board::CellState;
pub trait SinglePlayerBot {
    /// Create a new bot given the path to the resources dir.
    fn new(config: &Path) -> Self;

    /// Gets an action to perform based on the board state. This should be called
    /// every frame.
    fn get_move(&mut self) -> TetrisAction;

    /// Updates the current bot state assuming the player plays a given action.
    /// If the bot is playing, this will likely be the result of
    /// `bot.get_move()`.
    fn update_with(&mut self, action: TetrisAction);
}

struct Tasks {
    total_num: usize,
    time: u64,
    tetromino: Tetromino,
    position: Position,
    board: Board,
}

struct Worker {
    id: usize,
    task_rx: Receiver<Arc<Tasks>>,
    result_tx: Sender<(usize, f64)>,
}

impl Worker {
    fn run(&self, settings: Settings) {
        while let Ok(tasks) = self.task_rx.recv() {
            let mut best: Option<(usize, f64)> = None;

            for task_id in (self.id..tasks.total_num).step_by(NUM_WORKERS) {
                let actions = Bot::actions_from_id(task_id, tasks.position.x);
                let Some((tetromino, position)) = self.simulate(
                    &actions,
                    &tasks.board,
                    tasks.time,
                    &tasks.position,
                    &tasks.tetromino,
                ) else {
                    continue;
                };

                let score = Bot::eval(&tasks.board, &tetromino, &position, &settings);
                if best.is_none() || best.unwrap().1 < score {
                    best = Some((task_id, score));
                }
            }

            let result = best.unwrap_or((0, f64::NEG_INFINITY));
            if self.result_tx.send(result).is_err() {
                break;
            }
        }
    }

    fn simulate(
        &self,
        actions: &Vec<TetrisAction>,
        board: &Board,
        time: u64,
        position: &Position,
        tetromino: &Tetromino,
    ) -> Option<(Tetromino, Position)> {
        let mut simulator = Simulator::new(actions, board, time, position, tetromino);
        simulator.simulate()
    }
}

enum BotType {
    SinglePlayer,
    Multiplayer,
}

struct Bot {
    settings: Settings,
    bot_type: BotType,
    workers: Vec<JoinHandle<()>>,
    tasks_txs: Vec<Sender<Arc<Tasks>>>,
    result_rx: Receiver<(usize, f64)>,
    plan: VecDeque<TetrisAction>,
}

impl Bot {
    pub fn new(config: &Path, bot_type: BotType) -> Self {
        let settings = Settings::new(config.to_path_buf());
        let (result_tx, result_rx) = channel();

        let mut workers = Vec::with_capacity(NUM_WORKERS);
        let mut tasks_txs = Vec::with_capacity(NUM_WORKERS);

        for id in 0..NUM_WORKERS {
            let settings_clone = settings.clone();
            let (task_tx, task_rx) = channel();
            let res_tx = result_tx.clone();
            tasks_txs.push(task_tx);

            workers.push(thread::spawn(move || {
                let worker = Worker {
                    id,
                    task_rx,
                    result_tx: res_tx,
                };
                worker.run(settings_clone);
            }));
        }

        Self {
            settings,
            bot_type,
            workers,
            tasks_txs,
            result_rx,
            plan: VecDeque::new(),
        }
    }

    pub fn next_move(
        &mut self,
        time: u64,
        tetromino: Tetromino,
        position: Position,
        board: Board,
    ) -> TetrisAction {
        match self.bot_type {
            BotType::SinglePlayer => {
                if self.plan.is_empty() {
                    let tasks = Tasks {
                        total_num: Bot::total_tasks(&self),
                        time,
                        tetromino,
                        position,
                        board,
                    };
                    let actions = self.search(tasks);
                    self.plan = VecDeque::from(actions);
                    self.plan.pop_front().unwrap()
                } else {
                    self.plan.pop_front().unwrap()
                }
            }
            BotType::Multiplayer => {
                let tasks = Tasks {
                    total_num: Bot::total_tasks(&self),
                    time,
                    tetromino,
                    position,
                    board,
                };
                let actions = self.search(tasks);
                self.plan = VecDeque::from(actions);
                self.plan.pop_front().unwrap()
            }
        }
    }

    fn search(&self, tasks: Tasks) -> Vec<TetrisAction> {
        let x = tasks.position.x;
        let batch = Arc::new(tasks);

        // only send pointer to tasks
        for tx in &self.tasks_txs {
            tx.send(Arc::clone(&batch)).unwrap();
        }

        // receive exactly one best result from each worker
        let mut best_task_id = 0;
        let mut best_score = f64::MIN;
        for _ in 0..NUM_WORKERS {
            let (task_id, score) = self.result_rx.recv().unwrap();
            if score > best_score {
                best_task_id = task_id;
                best_score = score;
            }
        }

        Self::actions_from_id(best_task_id, x)
    }

    fn total_tasks(&self) -> usize {
        // Add 2 cols left and right
        4 * (self.settings.width + COL_BUFFER)
    }

    fn actions_from_id(task_id: usize, x: isize) -> Vec<TetrisAction> {
        let rot_idx = task_id % 4;
        let dx = (task_id / 4) as isize - x - (COL_BUFFER / 2) as isize;
        Bot::build_plan(rot_idx, dx)
    }

    fn build_plan(rot_idx: usize, dx: isize) -> Vec<TetrisAction> {
        let mut seq = Vec::new();
        seq.extend_from_slice(ROT_PLANS[rot_idx]);
        let shift = if dx < 0 {
            TetrisAction::L
        } else {
            TetrisAction::R
        };
        for _ in 0..dx.abs() {
            seq.push(shift);
        }

        seq.push(TetrisAction::H);
        seq
    }

    /// Source:
    /// https://codemyroad.wordpress.com/2013/04/14/tetris-ai-the-near-perfect-player/?utm_source=chatgpt.com
    fn eval(board: &Board, tetromino: &Tetromino, position: &Position, settings: &Settings) -> f64 {
        // tunable params
        const A: f64 = -0.510066;
        const B: f64 = 0.760666;
        const C: f64 = -0.356630;
        const D: f64 = -0.184483;

        let width = board.width;
        let height = board.height;
        let landed = settings
            .state(&tetromino.ttype, &tetromino.rotation)
            .0
            .clone();
        let landed = landed
            .iter()
            .map(|&cell| cell + *position)
            .collect::<Vec<Position>>();

        let mut aggregate_height: usize = 0;
        let mut cleared_lines: usize = 0;
        let mut holes: usize = 0;
        let mut bumpiness: usize = 0;

        let mut heights: Vec<usize> = vec![0; width];

        for row in (0..height).rev() {
            let mut clear = true;
            for col in 0..width {
                let pos = Position {
                    x: col as isize,
                    y: row as isize,
                };
                let filled = !board.is_empty(&pos) || landed.contains(&pos);
                if !filled {
                    clear = false;
                    if heights[col] != 0 {
                        holes += 1;
                    }
                }
                if filled && heights[col] == 0 {
                    heights[col] = row + 1;
                }
            }
            if clear {
                cleared_lines += 1;
            }
        }

        for i in 0..width {
            aggregate_height += heights[i];
            if i >= 1 {
                bumpiness += heights[i].abs_diff(heights[i - 1]);
            }
        }

        let score = A * aggregate_height as f64
            + B * cleared_lines as f64
            + C * holes as f64
            + D * bumpiness as f64;

        score
    }
}

impl Drop for Bot {
    fn drop(&mut self) {
        self.tasks_txs.clear(); // drop all txs, workers will exit loop now
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

/// Single player bot
pub struct SingleBot {
    manager: GameManager,
    bot: Bot,
}

impl SingleBot {
    pub fn topped_out(&self) -> bool {
        self.manager.status().0
    }

    pub fn lines_cleared(&self) -> usize {
        self.manager.lines_cleared()
    }
}

impl SinglePlayerBot for SingleBot {
    fn new(config: &Path) -> Self {
        // Create manager
        set_resources_dir(config.to_path_buf());
        let settings = Settings::new(config.to_path_buf());

        let (_action_tx, action_rx) = channel::<TetrisAction>();
        let manager = GameManager::new(
            settings.gravity,
            settings.gravity_decrease,
            settings.lock_delay,
            action_rx,
            Board::new(settings.width, settings.height),
            BagRandomizer::from_parts(settings.bag().into_iter(), settings.seed),
        );

        // Create Bot
        let bot = Bot::new(config, BotType::SinglePlayer);

        Self { manager, bot }
    }

    fn get_move(&mut self) -> TetrisAction {
        let (topped_out, time, tetromino, position) = self.manager.status();
        if topped_out {
            return TetrisAction::E;
        }

        if position == GameManager::spawn_position(self.manager.board())
            && tetromino.rotation == Rotation::Origin
        {
            self.bot.plan.clear();
        }

        self.bot
            .next_move(time, tetromino, position, self.manager.board().clone())
    }

    fn update_with(&mut self, action: TetrisAction) {
        let _ = self.manager.step(action);
    }
}

#[derive(Debug)]
pub struct GarbageLine {
    pub num_rows_to_create: usize,
    pub ticks_till_applied: usize,
}

pub trait MultiPlayerBot {
    /// Create a new bot given the path to the resources dir.
    fn new(config: &Path) -> Self;

    /// Create a new bot, with specific seed
    fn new_with_seed(config: &Path, seed: [u8; 16]) -> Self;

    /// Gets an action to perform based on the board state. This should be called
    /// every frame.
    fn get_move(&mut self) -> TetrisAction;

    /// Updates the current bot state assuming the player plays a given action.
    /// `p_actions[i]` is the action taken by player `i`. This should be called
    /// every frame.
    fn update_with(&mut self, p_actions: &[TetrisAction]);
}

impl MultiBot {
    pub fn topped_out(&self) -> [bool; 2] {
        [
            self.manager.players[0].topped_out,
            self.manager.players[1].topped_out,
        ]
    }

    pub fn lines_cleared(&self) -> [usize; 2] {
        [
            self.manager.players[0].game.lines_cleared(),
            self.manager.players[1].game.lines_cleared(),
        ]
    }
}

/// The GOOD multiplayer bot
pub struct MultiBot {
    bot: Bot,
    manager: MultiplayerManager,
}

impl MultiPlayerBot for MultiBot {
    fn new(config: &Path) -> Self {
        // Create manager
        set_resources_dir(config.to_path_buf());
        let settings = Settings::new(config.to_path_buf());
        let manager = MultiplayerManager::new(settings.seed);
        // Create Bot
        let bot = Bot::new(config, BotType::Multiplayer);

        Self { manager, bot }
    }

    fn new_with_seed(config: &Path, seed: [u8; 16]) -> Self {
        // Create manager
        set_resources_dir(config.to_path_buf());
        // let settings = Settings::new(config.to_path_buf());
        let manager = MultiplayerManager::new(seed);
        // Create Bot
        let bot = Bot::new(config, BotType::Multiplayer);

        Self { manager, bot }
    }

    fn get_move(&mut self) -> TetrisAction {
        let self_manager = &self.manager.players[0].game;
        let (topped_out, time, tetromino, position) = self_manager.status();
        if topped_out {
            return TetrisAction::E;
        }

        if position == GameManager::spawn_position(self_manager.board())
            && tetromino.rotation == Rotation::Origin
        {
            self.bot.plan.clear();
        }

        self.bot
            .next_move(time, tetromino, position, self_manager.board().clone())
    }

    fn update_with(&mut self, p_actions: &[TetrisAction]) {
        self.manager.tick(p_actions[0], p_actions[1]);
    }
}

/// Bad multiplayer bot, always perform hard drop
pub struct BadMultiBotHardDrop {
    manager: MultiplayerManager,
}

impl MultiPlayerBot for BadMultiBotHardDrop {
    fn new(config: &Path) -> Self {
        // Create manager
        set_resources_dir(config.to_path_buf());
        let settings = Settings::new(config.to_path_buf());
        let manager = MultiplayerManager::new(settings.seed);

        Self { manager }
    }

    fn new_with_seed(config: &Path, seed: [u8; 16]) -> Self {
        // Create manager
        set_resources_dir(config.to_path_buf());
        // let settings = Settings::new(config.to_path_buf());
        let manager = MultiplayerManager::new(seed);

        Self { manager }
    }

    fn get_move(&mut self) -> TetrisAction {
        TetrisAction::H
    }

    fn update_with(&mut self, p_actions: &[TetrisAction]) {
        self.manager.tick(p_actions[0], p_actions[1]);
    }
}

impl BadMultiBotHardDrop {
    pub fn topped_out(&self) -> [bool; 2] {
        [
            self.manager.players[0].topped_out,
            self.manager.players[1].topped_out,
        ]
    }

    pub fn lines_cleared(&self) -> [usize; 2] {
        [
            self.manager.players[0].game.lines_cleared(),
            self.manager.players[1].game.lines_cleared(),
        ]
    }
}

/// Bad multiplayer bot, always perform empty
pub struct BadMultiBotEmpty {
    manager: MultiplayerManager,
}

impl MultiPlayerBot for BadMultiBotEmpty {
    fn new(config: &Path) -> Self {
        // Create manager
        set_resources_dir(config.to_path_buf());
        let settings = Settings::new(config.to_path_buf());
        let manager = MultiplayerManager::new(settings.seed);

        Self { manager }
    }

    fn new_with_seed(config: &Path, seed: [u8; 16]) -> Self {
        // Create manager
        set_resources_dir(config.to_path_buf());
        // let settings = Settings::new(config.to_path_buf());
        let manager = MultiplayerManager::new(seed);

        Self { manager }
    }

    fn get_move(&mut self) -> TetrisAction {
        TetrisAction::E
    }

    fn update_with(&mut self, p_actions: &[TetrisAction]) {
        self.manager.tick(p_actions[0], p_actions[1]);
    }
}

impl BadMultiBotEmpty {
    pub fn topped_out(&self) -> [bool; 2] {
        [
            self.manager.players[0].topped_out,
            self.manager.players[1].topped_out,
        ]
    }

    pub fn lines_cleared(&self) -> [usize; 2] {
        [
            self.manager.players[0].game.lines_cleared(),
            self.manager.players[1].game.lines_cleared(),
        ]
    }
}
