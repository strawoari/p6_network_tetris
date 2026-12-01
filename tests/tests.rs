use std::path::PathBuf;

use p6_network_tetris::bot::bot::{MultiBot, MultiPlayerBot, SingleBot, SinglePlayerBot};

pub type MySinglePlayerBot = SingleBot;
pub type MyMultiPlayerBot = MultiBot;

#[test]
fn create_bot_and_get_any_action_test() {
    let config_path: PathBuf = "resources".into();
    let mut bot = MySinglePlayerBot::new(&config_path);
    let m = bot.get_move();
    bot.update_with(m);
}

#[test]
fn create_mut_bot_and_get_any_action_test() {
    let config_path: PathBuf = "resources".into();
    let mut bot = MyMultiPlayerBot::new(&config_path);
    let m = bot.get_move();
    bot.update_with(&[m, p6_network_tetris::bot::bot::TetrisAction::E]);
}
