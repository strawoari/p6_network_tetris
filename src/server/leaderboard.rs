use std::{collections::HashMap, fmt::Display};

use crate::client::client::GameResult;

const SCORES: [f64; 3] = [1.0, 0.5, 0.0];

#[derive(Debug)]
pub enum LeaderboardError {
    UpdateError,
    RegisterError
}

/// Leaderboard struct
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

    pub fn register(&mut self, name: String) -> Result<(), LeaderboardError> {
        if self.lookup_table.contains_key(&name) {
            return Err(LeaderboardError::RegisterError);
        }

        self.lookup_table.insert(name.clone(), self.leaderboard.len());
        self.leaderboard.push( 
            LeaderboardLine { name, elo: 0.0, wins: 0, losses: 0, draws: 0 }
        );
        self.dirty = true;
        Ok(())
    }

    pub fn update(&mut self, names: [&str; 2], results: [GameResult; 2]) -> Result<(), LeaderboardError> {
        if names[0] == names[1] {
            return Err(LeaderboardError::UpdateError);
        }

        if results[0] == results[1] && results[0] != GameResult::Draw {
            return Err(LeaderboardError::UpdateError);
        }

        let mut idxs: [usize; 2] = [usize::MAX; 2];

        for i in 0..2 {
            let Some(idx) = self.lookup_table.get(names[i]) else {
                return Err(LeaderboardError::UpdateError);
            };
            let Some(line) = self.leaderboard.get(*idx) else {
                return Err(LeaderboardError::UpdateError);
            };
            idxs[i] = *idx;
        }

        let new_elos = Self::new_elos(
            [self.leaderboard[idxs[0]].elo, self.leaderboard[idxs[1]].elo],
            &results);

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

        self.leaderboard.iter().take(limit.min(self.leaderboard.len()))
            .enumerate()
            .map(|(rank, line)| format!("{} {}\n", rank, line.to_string()))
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

            let expected = 1.0 / (1.0 + 10.0_f64.powf((elos[1-i] - elos[i]) / 400.0));
            new_elos[i] = elos[i] + 32.0 * (score - expected);
        }

        new_elos
    }

    // TODO: store it on disk: "The leaderboard should be persistent and 
    // live through server restarts, this implies that your server should 
    // serialize/deserialize the current leaderboard state to a file on disk."
}
