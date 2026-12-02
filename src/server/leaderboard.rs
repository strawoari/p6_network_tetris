use std::{collections::HashMap, fmt::Display};

use crate::client::client::GameResult;

enum LeaderboardError {
    UpdateError
}

/// Vec of name and leaderboard lines
#[derive(Debug)]
pub struct Leaderboard {
    leaderboard: Vec<LeaderboardLine>,
    lookup_table: HashMap<String, usize>,
    dirty: bool,
}

#[derive(Debug)]
pub struct LeaderboardLine {
    name: String,
    elo: f64,
    wins: u32,
    losses: u32,
    draws: u32,
}

impl Display for LeaderboardLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} {} {} {}", 
            self.name,
            self.elo,
            self.wins,
            self.losses,
            self.draws,
        )
    }
}

impl Leaderboard {
    pub fn new() -> Self {
        Leaderboard { 
            leaderboard: Vec::new(), 
            lookup_table: HashMap::new(),
            dirty: false 
        }
    }

    pub fn register(&mut self, name: String) {
        self.lookup_table.insert(name.clone(), self.leaderboard.len());
        self.leaderboard.push( 
            LeaderboardLine { name, elo: 0.0, wins: 0, losses: 0, draws: 0 }
        );
        self.dirty = true;
    }

    pub fn update(&mut self, names: [&str; 2], elos: [f64; 2],
            results: [GameResult; 2]) -> Result<(), LeaderboardError> {
        if names[0] == names[1] {
            return Err(LeaderboardError::UpdateError);
        }

        if results[0] == results[1] && results[0] != GameResult::Draw {
            return Err(LeaderboardError::UpdateError);
        }

        for i in 0..2 {
            let Some(idx) = self.lookup_table.get(names[i]) else {
                return Err(LeaderboardError::UpdateError);
            };
            let Some(line) = self.leaderboard.get_mut(*idx) else {
                return Err(LeaderboardError::UpdateError);
            };
            line.elo = elos[i];

            match results[i] {
                GameResult::Win => line.wins += 1,
                GameResult::Lose => line.losses += 1,
                GameResult::Draw => line.draws += 1,
            };
        }
        self.dirty = true;
        Ok(())
    }

    pub fn show(&mut self, limit: usize) -> String {
        // if dirty, sort in descending order
        if self.dirty == true {
            self.leaderboard.sort_by((|lhs, rhs| rhs.elo.total_cmp(&lhs.elo)));
            for (idx, line) in self.leaderboard.iter().enumerate() {
                if let Some(old_idx) =  self.lookup_table.get_mut(&line.name) {
                    *old_idx = idx;
                }
            }
            self.dirty = false;
        }

        self.leaderboard.iter().take(limit)
            .enumerate()
            .map(|(rank, line)| format!("{} {}\n", rank, line.to_string()))
            .collect()
    }
}
