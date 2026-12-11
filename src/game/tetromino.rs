use std::{
    fmt::Display,
    ops::{Add, AddAssign},
};

use crate::{
    game::{manager::ManagerError, setting::SETTINGS},
    server::protocol::ProtocolError,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TetrominoType {
    I,
    J,
    L,
    O,
    S,
    T,
    Z,
}

impl Into<TetrominoType> for &str {
    fn into(self) -> TetrominoType {
        match self {
            "i" => TetrominoType::I,
            "j" => TetrominoType::J,
            "l" => TetrominoType::L,
            "o" => TetrominoType::O,
            "s" => TetrominoType::S,
            "t" => TetrominoType::T,
            "z" => TetrominoType::Z,
            _ => panic!("Cannot convert {} into TetrominoType", self),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TetrisAction {
    /// Rotate 90 degrees clockwise
    C,
    /// Rotate 90 degrees counter-clockwise
    W,
    /// Move piece left
    L,
    /// Move piece right
    R,
    /// Move piece down
    D,
    /// Hard drop piece
    H,
    /// No action
    E,
    /// Quit game
    Q,
    /// Show board (for debugging)
    S,
}

impl Into<TetrisAction> for &u8 {
    fn into(self) -> TetrisAction {
        match self.to_ascii_lowercase() {
            b'c' => TetrisAction::C,
            b'w' => TetrisAction::W,
            b'l' => TetrisAction::L,
            b'r' => TetrisAction::R,
            b'd' => TetrisAction::D,
            b'h' => TetrisAction::H,
            b'e' => TetrisAction::E,
            b'q' => TetrisAction::Q,
            _ => panic!("Invalid input command"),
        }
    }
}

impl TryInto<TetrisAction> for &str {
    type Error = ProtocolError;
    fn try_into(self) -> Result<TetrisAction, Self::Error> {
        match self.to_ascii_lowercase().as_str() {
            "c" => Ok(TetrisAction::C),
            "w" => Ok(TetrisAction::W),
            "l" => Ok(TetrisAction::L),
            "r" => Ok(TetrisAction::R),
            "d" => Ok(TetrisAction::D),
            "h" => Ok(TetrisAction::H),
            "e" => Ok(TetrisAction::E),
            "q" => Ok(TetrisAction::Q),
            _ => Err(ProtocolError::ParseTetrisActionError),
        }
    }
}

impl Into<TetrisAction> for char {
    fn into(self) -> TetrisAction {
        match self.to_ascii_lowercase() {
            'c' => TetrisAction::C,
            'w' => TetrisAction::W,
            'l' => TetrisAction::L,
            'r' => TetrisAction::R,
            'd' => TetrisAction::D,
            'h' => TetrisAction::H,
            'e' => TetrisAction::E,
            'q' => TetrisAction::Q,
            _ => panic!("Invalid input command"),
        }
    }
}

impl Into<u8> for TetrisAction {
    fn into(self) -> u8 {
        match self {
            TetrisAction::C => b'C',
            TetrisAction::W => b'W',
            TetrisAction::L => b'L',
            TetrisAction::R => b'R',
            TetrisAction::D => b'D',
            TetrisAction::H => b'H',
            TetrisAction::E => b'E',
            _ => panic!(),
        }
    }
}

impl Display for TetrisAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TetrisAction::C => write!(f, "C"),
            TetrisAction::W => write!(f, "W"),
            TetrisAction::L => write!(f, "L"),
            TetrisAction::R => write!(f, "R"),
            TetrisAction::D => write!(f, "D"),
            TetrisAction::H => write!(f, "H"),
            TetrisAction::E => write!(f, "E"),
            _ => panic!(),
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rotation {
    Origin = 0,
    Right = 1,
    Inversion = 2,
    Left = 3,
}

impl Rotation {
    pub fn clockwise(&self) -> Rotation {
        match self {
            Rotation::Origin => Rotation::Right,
            Rotation::Right => Rotation::Inversion,
            Rotation::Inversion => Rotation::Left,
            Rotation::Left => Rotation::Origin,
        }
    }

    pub fn counter_clockwise(&self) -> Rotation {
        match self {
            Rotation::Origin => Rotation::Left,
            Rotation::Right => Rotation::Origin,
            Rotation::Inversion => Rotation::Right,
            Rotation::Left => Rotation::Inversion,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WallKick {
    Normal,
    I,
    O,
}

impl Into<WallKick> for &str {
    fn into(self) -> WallKick {
        match self {
            "Normal" => WallKick::Normal,
            "I" => WallKick::I,
            "O" => WallKick::O,
            _ => panic!("Cannot convert {} into WallKick", self),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub x: isize,
    pub y: isize,
}

impl Add<Self> for Position {
    type Output = Self;
    fn add(self, rhs: Self) -> Self::Output {
        Position {
            x: self.x + rhs.x,
            y: self.y + rhs.y,
        }
    }
}

impl AddAssign for Position {
    fn add_assign(&mut self, rhs: Self) {
        self.x += rhs.x;
        self.y += rhs.y;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TetrominoState(pub Vec<Position>);

#[derive(Debug, Clone)]
pub struct Tetromino {
    pub ttype: TetrominoType,
    pub rotation: Rotation,
}

impl Tetromino {
    pub fn new(ttype: TetrominoType) -> Self {
        Self {
            ttype,
            rotation: Rotation::Origin,
        }
    }

    pub fn state(&self) -> &TetrominoState {
        SETTINGS.state(&self.ttype, &self.rotation)
    }

    /// Try to rotate, but don't change the actual states
    pub fn peek_rotate(&self, action: TetrisAction) -> Result<&TetrominoState, ManagerError> {
        match action {
            TetrisAction::C => Ok(SETTINGS.state(&self.ttype, &self.rotation.clockwise())),
            TetrisAction::W => Ok(SETTINGS.state(&self.ttype, &self.rotation.counter_clockwise())),
            _ => Err(ManagerError::ActionError),
        }
    }

    pub fn rotate(&mut self, action: TetrisAction) -> Result<(), ManagerError> {
        match action {
            TetrisAction::C => self.rotation = self.rotation.clockwise(),
            TetrisAction::W => self.rotation = self.rotation.counter_clockwise(),
            TetrisAction::L
            | TetrisAction::R
            | TetrisAction::D
            | TetrisAction::H
            | TetrisAction::E
            | TetrisAction::Q
            | TetrisAction::S => return Err(ManagerError::ActionError),
        };
        Ok(())
    }
}
