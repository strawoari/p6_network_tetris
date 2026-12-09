use std::iter::zip;
use std::sync::mpsc::Receiver;

use crate::game::board::Board;
use crate::game::setting::SETTINGS;
use crate::game::tetromino::{Position, TetrisAction, Tetromino, TetrominoState, TetrominoType};

use crate::game::bag_randomizer::{self, BagRandomizer};

#[derive(Debug, PartialEq)]
pub enum ManagerError {
    PositionNotOnBoard,
    InsertIntoOccupiedPosition,
    RemoveFromEmptyPosition,
    ActionError,
    ReceiveError,
    MoveWhenToppedOut,
}

/// What happened during a single Step.
#[derive(Debug, Clone, Copy)]
pub struct StepOutcome {
    /// Number of full rows cleared when the piece locked this frame (0 if none).
    pub lines_cleared: usize,
    /// True if the player topped out this frame; the game is over.
    pub topped_out: bool,
    /// True if a piece locked this frame.
    pub locked: bool,
}

#[derive(Debug)]
pub struct GameManager {
    rx: Receiver<TetrisAction>,
    /// Frames elapsed since the current piece was last forced down by gravity.
    time: u64,
    gravity: u64,
    /// Amount subtracted from `gravity` on a frame where a soft drop is held.
    gravity_decrease: u64,
    /// Frames a piece may rest on the ground before it locks into place.
    lock_delay: u64,
    board: Board,
    bag_randomizer: BagRandomizer<TetrominoType>,
    position: Position,
    tetromino: Tetromino,
    lines_cleared: usize,
    topped_out: bool,
}

impl GameManager {
    pub fn new(
        gravity: u64,
        gravity_decrease: u64,
        lock_delay: u64,
        rx: Receiver<TetrisAction>,
        board: Board,
        mut bag_randomizer: BagRandomizer<TetrominoType>,
    ) -> Self {
        let position = Self::spawn_position(&board); // refactored this bc is used again
        let tetromino = Tetromino::new(*bag_randomizer.cur());
        // The first piece is now in play, so move past it in the bag.
        bag_randomizer.next();

        Self {
            rx,
            time: 0,
            gravity,
            gravity_decrease,
            lock_delay,
            board,
            bag_randomizer,
            position,
            tetromino,
            lines_cleared: 0,
            topped_out: false,
        }
    }

    pub fn show(&self) {
        self.board.print();
    }

    /// Only for debugging
    pub fn show_with_tetromino(&self) {
        self.board
            .print_with_tetromino(&self.tetromino, &self.position);
    }

    pub fn show_as_string(&self) -> String {
        self.board
            .as_string_with_tetromino(&self.tetromino, &self.position)
    }

    /// Deprecated function, use sync version: step()
    pub fn auto_run(&mut self) -> Result<usize, ManagerError> {
        loop {
            let Ok(action) = self.rx.recv() else {
                return Err(ManagerError::ReceiveError);
            };

            if action == TetrisAction::Q {
                break;
            }

            if action == TetrisAction::S {
                self.show_with_tetromino();
                continue;
            }

            let outcome = self.step(action)?;
            if outcome.topped_out {
                return Ok(self.lines_cleared);
            }
        }
        Ok(self.lines_cleared)
    }

    /// Advances the game by exactly one frame for the given action and return report.
    //  For accommodating Multiplayer!
    /// A coordinator can `step` several boards in lockstep and react to
    // `lines_cleared` / `topped_out` between frames.
    pub fn step(&mut self, action: TetrisAction) -> Result<StepOutcome, ManagerError> {
        if self.topped_out {
            return Err(ManagerError::MoveWhenToppedOut);
        }

        // (2) Perform the action for this frame.
        // Soft (D) lowers gravity & cont;
        // Hard (H) moves piece to the floor and returns None.
        let soft_drop = action == TetrisAction::D;
        if self.movement(action).is_none() {
            let result = self.lock_piece();
            if let Ok(outcome) = result {
                self.lines_cleared += outcome.lines_cleared;
                self.topped_out = outcome.topped_out;
            }
            return result;
        }

        // (3) Advance gravity / lock delay.
        self.time += 1;

        let effective_gravity = if soft_drop {
            self.gravity.saturating_sub(self.gravity_decrease).max(1)
        } else {
            self.gravity
        };

        let can_down = self.can_move_down();
        if can_down && self.time >= effective_gravity {
            self.position += Position { x: 0, y: -1 };
            self.time = 0;
        } else if !can_down && self.time >= self.lock_delay {
            // The piece has rested on the ground for `lock_delay` frames.
            let result = self.lock_piece();
            if let Ok(outcome) = result {
                self.lines_cleared += outcome.lines_cleared;
                self.topped_out = outcome.topped_out;
            }
            return result;
        }

        Ok(StepOutcome {
            lines_cleared: 0,
            topped_out: false,
            locked: false,
        })
    }

    pub fn lines_cleared(&self) -> usize {
        self.lines_cleared
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    pub fn board_mut(&mut self) -> &mut Board {
        &mut self.board
    }

    pub fn garbage_cause_topping_out(&mut self) {
        self.topped_out = true
    }

    /// return (topped_out, time, tetromino, position)
    pub fn status(&self) -> (bool, u64, Tetromino, Position) {
        (
            self.topped_out,
            self.time,
            self.tetromino.clone(),
            self.position,
        )
    }

    /// Column/row a new piece spawns at Position of horizontally centered, at the top of
    /// the playfield (row `height`).
    pub fn spawn_position(board: &Board) -> Position {
        Position {
            x: ((board.width - 1) / 2) as isize,
            y: board.height as isize,
        }
    }

    /// True if the current piece can fall one more row without hitting the
    /// floor or a filled cell.
    fn can_move_down(&self) -> bool {
        self.is_valid_state(self.tetromino.state(), Position { x: 0, y: -1 })
    }
    /// Fills the current piece into the board.
    // `Ok(true)` if the player topped out (game over)
    // Otherwise clears lines, draws the next piece and returns `Ok(false)`.
    fn lock_piece(&mut self) -> Result<StepOutcome, ManagerError> {
        let cells: Vec<Position> = self
            .tetromino
            .state()
            .0
            .iter()
            .map(|point| self.position + point.clone())
            .collect();

        let mut topped_out = false;
        for cell in cells {
            match self.board.insert(cell) {
                Ok(within_field) => topped_out |= !within_field,
                // A cell off the grid or already filled means the piece jammed
                // into the stack: treat it as a top-out.
                Err(_) => topped_out = true,
            }
        }

        if topped_out {
            return Ok(StepOutcome {
                topped_out: true,
                lines_cleared: 0,
                locked: true,
            });
        }

        let lines_cleared = self.board.elimination();
        self.spawn_next();
        Ok(StepOutcome {
            topped_out: false,
            lines_cleared,
            locked: true,
        })
    }

    /// Draws the next tetromino from the bag and resets it to the spawn state.
    fn spawn_next(&mut self) {
        self.tetromino = Tetromino::new(*self.bag_randomizer.cur());
        self.bag_randomizer.next();
        self.position = Self::spawn_position(&self.board);
        self.time = 0;
    }

    // Check if next state valid
    fn is_valid_state(&self, new_state: &TetrominoState, offset: Position) -> bool {
        let new_position = self.position + offset;
        for point in &new_state.0 {
            if !self.board.is_empty(&(new_position + point.clone())) {
                return false;
            }
        }
        true
    }

    /// return Some(true) if move successfully
    /// return Some(false) if cannot move
    /// return None if the piece reached the bottom and must lock (hard drop)
    pub fn movement(&mut self, action: TetrisAction) -> Option<bool> {
        match action {
            TetrisAction::C => {
                let offsets_start =
                    SETTINGS.wall_kick(&self.tetromino.ttype, &self.tetromino.rotation);
                let offsets_end =
                    SETTINGS.wall_kick(&self.tetromino.ttype, &self.tetromino.rotation.clockwise());

                let offsets = zip(offsets_start, offsets_end).map(|(&s, &e)| Position {
                    x: s.x - e.x,
                    y: s.y - e.y,
                });

                for offset in offsets {
                    let Ok(new_state) = self.tetromino.peek_rotate(action) else {
                        continue;
                    };
                    if self.is_valid_state(&new_state, offset) {
                        self.tetromino.rotate(action).unwrap();
                        self.position += offset;
                        return Some(true);
                    }
                }
                Some(false)
            }
            TetrisAction::W => {
                let offsets_start =
                    SETTINGS.wall_kick(&self.tetromino.ttype, &self.tetromino.rotation);
                let offsets_end = SETTINGS.wall_kick(
                    &self.tetromino.ttype,
                    &self.tetromino.rotation.counter_clockwise(),
                );

                let offsets = zip(offsets_start, offsets_end).map(|(&s, &e)| Position {
                    x: s.x - e.x,
                    y: s.y - e.y,
                });

                for offset in offsets {
                    let Ok(new_state) = self.tetromino.peek_rotate(action) else {
                        continue;
                    };
                    if self.is_valid_state(&new_state, offset) {
                        self.tetromino.rotate(action).unwrap();
                        self.position += offset;
                        return Some(true);
                    }
                }
                Some(false)
            }
            TetrisAction::D => {
                // Soft drop shouldn't make the piece move down directly; it only
                // lowers gravity for this frame (in run function!).
                // Old impl made D into an instant 1-row drop.
                Some(true)
            }
            TetrisAction::L => {
                let offset = Position { x: -1, y: 0 };
                if self.is_valid_state(&self.tetromino.state(), offset) {
                    self.position += offset;
                    return Some(true);
                }
                Some(false)
            }
            TetrisAction::R => {
                let offset = Position { x: 1, y: 0 };

                if self.is_valid_state(&self.tetromino.state(), offset) {
                    self.position += offset;
                    return Some(true);
                }
                Some(false)
            }
            TetrisAction::E => Some(true),
            TetrisAction::H => {
                let mut offset = Position { x: 0, y: -1 };
                while self.is_valid_state(&self.tetromino.state(), offset) {
                    offset += Position { x: 0, y: -1 };
                }
                self.position += offset + Position { x: 0, y: 1 };
                None
            }
            // obsolete
            TetrisAction::S | TetrisAction::Q => Some(true),
        }
    }

    // pub fn to_board_state(&self) -> crate::bot_old::BoardState {
    //     let mut grid = [[CellState::Empty; 10]; 20];
    //     for r in 0..20.min(self.board.height) {
    //         for c in 0..10.min(self.board.width) {
    //             if !self.board.is_empty(&Position(c as isize, r as isize)) {
    //                 grid[r][c] = CellState::Filled;
    //             }
    //         }
    //     }
    //     let tetromino = self.tetromino.ttype;
    //     crate::bot_old::BoardState {
    //         tetromino_row: self.position.1 as usize,
    //         tetromino_col: self.position.0 as usize,
    //         tetromino_rotation: self.tetromino.rotation as usize,
    //         tetromino,
    //         board: grid,
    //     }
    // }
}
