use std::iter::zip;

use crate::board::Board;
use crate::board_light::BoardLight;
use crate::manager::{ManagerError, StepOutcome};
use crate::setting::SETTINGS;
use crate::tetromino::{Position, TetrisAction, Tetromino, TetrominoState};

// pub struct SimulationResult {
//     tetromino: Tetromino,
//     position: Position,
//     last_step_outcome: Option<StepOutcome>,
// }

pub enum SimulatorError {
    CannotFinishPlan,
    ManagerError
}

/// A light-weight GameManager
pub struct Simulator<'a> {
    actions: &'a Vec<TetrisAction>,
    time: u64,
    gravity: u64,
    gravity_decrease: u64,
    lock_delay: u64,
    board: BoardLight<'a>,
    position: Position,
    tetromino: Tetromino,
}

impl<'a> Simulator<'a> {
    pub fn new(
        actions: &'a Vec<TetrisAction>,
        board: &'a Board,
        time: u64,
        position: &Position,
        tetromino: &Tetromino,
    ) -> Self {
        Self {
            actions,
            time,
            gravity: SETTINGS.gravity,
            gravity_decrease: SETTINGS.gravity_decrease,
            lock_delay: SETTINGS.lock_delay,
            board: BoardLight::from(board),
            position: position.clone(),
            tetromino: tetromino.clone(),
        }
    }

    /// return None if cannot finish all actions (except for soft/hard drop)
    /// return Some((Tetromino, Position)) otherwise
    pub fn simulate(&mut self) -> Option<(Tetromino, Position)> {
        for action in self.actions {
            if action == &TetrisAction::Q {
                panic!("Should not pass TetrisAction::Q into simulator.")
            }

            if action == &TetrisAction::S {
                self.show_with_tetromino();
                continue;
            }

            let Ok(step_result) = self.step(action.clone()) else {
                return None;
            };

            if step_result.topped_out {
                return None;
            }

            if step_result.locked {
                break;
            }
        }

        Some((self.tetromino.clone(), self.position))
    }

    /// For debugging
    fn show_with_tetromino(&self) {
        let cells = SETTINGS
            .state(&self.tetromino.ttype, &self.tetromino.rotation)
            .0
            .iter()
            .map(|offset| *offset + self.position)
            .collect::<Vec<Position>>();

        for r in (0..self.board.0.height).rev() {
            for c in 0..self.board.0.width {
                let pos = Position(r as isize, c as isize);
                if cells.contains(&pos) || !self.board.is_empty(&pos)
                {
                    print!("o")
                }
            }
            println!()
        }
    }

    /// Advances the game by exactly one frame for the given action and return report.
    //  For accomodating Multiplayer!
    /// A coordinator can `step` several boards in lockstep and react to
    // `lines_cleared` / `topped_out` between frames.
    pub fn step(&mut self, action: TetrisAction) -> Result<StepOutcome, SimulatorError> {
        // (2) Perform the action for this frame.
        // Soft (D) lowers gravity & cont;
        // Hard (H) moves piece to the floor and returns None.
        let soft_drop = action == TetrisAction::D;
        // simulator.rs -> Simulator::step
        let soft_drop = action == TetrisAction::D;
        match self.movement(action) {
            None => {
                return self
                    .simulate_lock_piece()
                    .map_err(|_| SimulatorError::ManagerError);
            }
            Some(false) => {
                return Err(SimulatorError::CannotFinishPlan);
            }
            Some(true) => {}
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
            self.position += Position(0, -1);
            self.time = 0;
        } else if !can_down && self.time >= self.lock_delay {
            // The piece has rested on the ground for `lock_delay` frames.
            let Ok(result) = self.simulate_lock_piece() else {
                return Err(SimulatorError::ManagerError);
            };
            return Ok(result);
        }

        Ok(StepOutcome { lines_cleared: 0, topped_out: false, locked: false })
    }

    /// True if the current piece can fall one more row without hitting the
    /// floor or a filled cell.
    fn can_move_down(&self) -> bool {
        self.is_valid_state(self.tetromino.state(), Position(0, -1))
    }

    /// Simulate lock piece, but don't modify board
    // `Ok(true)` if the player topped out (game over)
    // Otherwise clears lines, draws the next piece and returns `Ok(false)`.
    fn simulate_lock_piece(&mut self) -> Result<StepOutcome, ManagerError> {
        let cells: Vec<Position> = self
            .tetromino
            .state()
            .0
            .iter()
            .map(|point| self.position + point.clone())
            .collect();

        let mut topped_out = false;
        for cell in cells {
            match self.board.simulate_insert(cell) {
                Ok(within_field) => topped_out |= !within_field,
                // A cell off the grid or already filled means the piece jammed
                // into the stack: treat it as a top-out.
                Err(_) => topped_out = true,
            }
        }

        Ok(StepOutcome {
            topped_out,
            lines_cleared: 0, // In simulation, lines_cleared will always be 0
            locked: true,
        })
    }

    /// Check if next state valid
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
                let offsets_start = SETTINGS.wall_kick(
                    &self.tetromino.ttype,
                    &self.tetromino.rotation,
                );
                let offsets_end = SETTINGS.wall_kick(
                    &self.tetromino.ttype,
                    &self.tetromino.rotation.clockwise(),
                );

                let offsets = zip(offsets_start, offsets_end)
                    .map(|(&s, &e)| Position(s.0 - e.0, s.1 - e.1));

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
                let offsets_start = SETTINGS.wall_kick(
                    &self.tetromino.ttype,
                    &self.tetromino.rotation,
                );
                let offsets_end = SETTINGS.wall_kick(
                    &self.tetromino.ttype,
                    &self.tetromino.rotation.counter_clockwise(),
                );

                let offsets = zip(offsets_start, offsets_end)
                    .map(|(&s, &e)| Position(s.0 - e.0, s.1 - e.1));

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
                let offset = Position(-1, 0);
                if self.is_valid_state(&self.tetromino.state(), offset) {
                    self.position += offset;
                    return Some(true);
                }
                Some(false)
            }
            TetrisAction::R => {
                let offset = Position(1, 0);

                if self.is_valid_state(&self.tetromino.state(), offset) {
                    self.position += offset;
                    return Some(true);
                }
                Some(false)
            }
            TetrisAction::E => Some(true),
            TetrisAction::H => {
                let mut offset = Position(0, -1);
                while self.is_valid_state(&self.tetromino.state(), offset) {
                    offset += Position(0, -1);
                }
                self.position += offset + Position(0, 1);
                None
            }
            // obsolete
            TetrisAction::S | TetrisAction::Q => panic!(),
        }
    }
}
