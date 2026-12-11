use std::{
    collections::HashMap,
    fmt::Display,
    fs::{OpenOptions, create_dir_all, read_to_string},
    io::Write,
    path::PathBuf,
    str::FromStr,
};

use crate::{client::client::GameResult, server::protocol::ProtocolError};

const SCORES: [f64; 3] = [1.0, 0.5, 0.0];

pub const LEADERBOARD_SAVE_PATH: &str = "data/leaderboard.txt";

#[derive(Debug)]
pub enum LeaderboardError {
    UpdateError,
    RegisterError,
    SaveError,
    PathError,
}

/// Leaderboard struct
#[derive(Debug)]
pub struct Leaderboard {
    leaderboard: Vec<LeaderboardLine>,
    lookup_table: HashMap<String, usize>,
    // dirty: bool,
}

impl Display for Leaderboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let str: String = self
            .leaderboard
            .iter()
            .map(|line| format!("{}\n", line.to_string()))
            .collect();
        write!(f, "{}", str)
    }
}

impl FromStr for Leaderboard {
    type Err = ProtocolError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let leaderboard = s
            .trim()
            .lines()
            .map(|line| LeaderboardLine::from_str(line))
            .collect::<Result<Vec<LeaderboardLine>, ProtocolError>>()?;

        let lookup_table = leaderboard
            .iter()
            .enumerate()
            .map(|(idx, line)| (line.username.clone(), idx))
            .collect();

        Ok(Leaderboard {
            leaderboard,
            lookup_table,
            // dirty: false,
        })
    }
}

#[derive(Debug)]
pub struct LeaderboardLine {
    username: String,
    elo: f64,
    wins: u32,
    losses: u32,
    draws: u32,
}

impl FromStr for LeaderboardLine {
    type Err = ProtocolError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut line = s.trim().split_whitespace();

        _ = line.next(); // skip index
        let Some(username) = line.next() else {
            return Err(Self::Err::ParseLeaderboardError);
        };

        let Some(elo) = line.next() else {
            return Err(Self::Err::ParseLeaderboardError);
        };
        let Ok(elo) = elo.parse::<f64>() else {
            return Err(Self::Err::ParseLeaderboardError);
        };

        let Some(wins) = line.next() else {
            return Err(Self::Err::ParseLeaderboardError);
        };
        let Ok(wins) = wins.parse::<u32>() else {
            return Err(Self::Err::ParseLeaderboardError);
        };

        let Some(losses) = line.next() else {
            return Err(Self::Err::ParseLeaderboardError);
        };
        let Ok(losses) = losses.parse::<u32>() else {
            return Err(Self::Err::ParseLeaderboardError);
        };

        let Some(draws) = line.next() else {
            return Err(Self::Err::ParseLeaderboardError);
        };
        let Ok(draws) = draws.parse::<u32>() else {
            return Err(Self::Err::ParseLeaderboardError);
        };

        Ok(LeaderboardLine {
            username: username.to_string(),
            elo,
            wins,
            losses,
            draws,
        })
    }
}

impl Display for LeaderboardLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {} {} {} {}",
            self.username, self.elo, self.wins, self.losses, self.draws,
        )
    }
}

impl Leaderboard {
    pub fn new() -> Self {
        Leaderboard {
            leaderboard: Vec::new(),
            lookup_table: HashMap::new(),
            // dirty: false,
        }
    }

    /// Load Leaderboard from disk
    pub fn from_path(path: &PathBuf) -> Self {
        let Ok(leaderboard) = read_to_string(path) else {
            // file doesn't exist, return an empty leaderboard
            return Leaderboard::new();
        };

        Leaderboard::from_str(&leaderboard).unwrap_or(Leaderboard::new())
    }

    pub fn save_to_path(&mut self, path: &PathBuf) -> Result<(), LeaderboardError> {
        create_dir_all(path.parent().unwrap()).unwrap();
        self.sort();
        let Ok(mut file) = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)
        else {
            return Err(LeaderboardError::PathError);
        };
        if file.write_all(self.show().as_bytes()).is_err() {
            return Err(LeaderboardError::SaveError);
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.leaderboard.len()
    }

    pub fn is_registered(&self, username: &str) -> bool {
        self.lookup_table.contains_key(username)
    }

    pub fn register(&mut self, username: String) -> Result<(), LeaderboardError> {
        if self.lookup_table.contains_key(&username) {
            return Err(LeaderboardError::RegisterError);
        }

        self.lookup_table
            .insert(username.clone(), self.leaderboard.len());
        self.leaderboard.push(LeaderboardLine {
            username,
            elo: 0.0,
            wins: 0,
            losses: 0,
            draws: 0,
        });
        // self.dirty = true;
        let _ = self.save_to_path(&PathBuf::from(LEADERBOARD_SAVE_PATH));
        Ok(())
    }

    pub fn update(
        &mut self,
        usernames: [&str; 2],
        results: [GameResult; 2],
    ) -> Result<(), LeaderboardError> {
        if usernames[0] == usernames[1] {
            return Err(LeaderboardError::UpdateError);
        }

        if results[0] == results[1] && results[0] != GameResult::Draw {
            return Err(LeaderboardError::UpdateError);
        }

        let mut idxs: [usize; 2] = [usize::MAX; 2];

        for i in 0..2 {
            let Some(idx) = self.lookup_table.get(usernames[i]) else {
                return Err(LeaderboardError::UpdateError);
            };
            let Some(_line) = self.leaderboard.get(*idx) else {
                return Err(LeaderboardError::UpdateError);
            };
            idxs[i] = *idx;
        }

        let new_elos = Self::new_elos(
            [self.leaderboard[idxs[0]].elo, self.leaderboard[idxs[1]].elo],
            &results,
        );

        // Update only after 2 lines are finded
        for i in 0..2 {
            let line = self.leaderboard.get_mut(idxs[i]).unwrap();
            line.elo = new_elos[i];
            match results[i] {
                GameResult::Win => line.wins += 1,
                GameResult::Lose => line.losses += 1,
                GameResult::Draw => line.draws += 1,
            };
        }
        // self.dirty = true;
        let _ = self.save_to_path(&PathBuf::from(LEADERBOARD_SAVE_PATH));
        Ok(())
    }

    fn sort(&mut self) {
        self.leaderboard
            .sort_by(|lhs, rhs| rhs.elo.total_cmp(&lhs.elo));
        for (idx, line) in self.leaderboard.iter().enumerate() {
            if let Some(old_idx) = self.lookup_table.get_mut(&line.username) {
                *old_idx = idx;
            }
        }
        // self.dirty = false;
    }

    pub fn show(&mut self) -> String {
        // if dirty, sort in descending order
        // if self.dirty == true {
        //     self.sort();
        // }

        self.leaderboard
            .iter()
            .take(self.leaderboard.len())
            .enumerate()
            .map(|(rank, line)| format!("{} {}\n", rank + 1, line.to_string()))
            .collect()
    }

    fn new_elos(elos: [f64; 2], results: &[GameResult; 2]) -> [f64; 2] {
        let mut new_elos = [0.0; 2];
        for i in 0..2 {
            let score = match results[i] {
                GameResult::Win => SCORES[0],
                GameResult::Draw => SCORES[1],
                GameResult::Lose => SCORES[2],
            };

            let expected = 1.0 / (1.0 + 10.0_f64.powf((elos[1 - i] - elos[i]) / 400.0));
            new_elos[i] = elos[i] + 32.0 * (score - expected);
        }

        new_elos
    }
}

// impl Drop for Leaderboard {
//     fn drop(&mut self) {
//         self.save_to_path(&PathBuf::from(LEADERBOARD_SAVE_PATH))
//             .unwrap();
//     }
// }
