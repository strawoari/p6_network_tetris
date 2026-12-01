use crate::{
    game::board::{Board, CellState},
    game::manager::ManagerError,
    game::tetromino::Position,
};

#[derive(Debug, Clone)]
pub struct BoardLight<'a>(pub &'a Board);

impl<'a> BoardLight<'a> {
    pub fn from(board: &'a Board) -> Self {
        Self(board)
    }

    fn get(&self, position: &Position) -> Option<&CellState> {
        self.0.get(position)
    }

    /// return true if it is a empty position (including topped out)
    /// return false if it is non-empty or the position doesn't exist
    pub fn is_empty(&self, position: &Position) -> bool {
        self.0.is_empty(position)
    }

    /// True if any filled cell sits at or above row `height` (a top-out).
    /// Locked cells never reach the spawn buffer during normal play, so this
    /// only becomes true after garbage shifts the stack too high.
    pub fn is_topped_out(&self, cells: &Vec<Position>) -> bool {
        for position in cells {
            if position.y >= self.0.height as isize {
                return true;
            }
        }
        false
    }

    /// Simulate insertion, but don't modify board
    // `Ok(false)` for if the cell lies above the playfield (a top-out),
    // `Ok(true)` for normal Fill
    /// Error if the cell is off-grid or already occupied.
    pub fn simulate_insert(&mut self, position: Position) -> Result<bool, ManagerError> {
        if position.y >= self.0.height as isize {
            return Ok(false);
        }

        let Some(pos) = self.get(&position) else {
            return Err(ManagerError::PositionNotOnBoard);
        };
        if *pos == CellState::Filled {
            return Err(ManagerError::InsertIntoOccupiedPosition);
        }
        Ok(true)
    }
}
