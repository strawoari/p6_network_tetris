use std::path::{Path, PathBuf};
use std::{sync::mpsc::channel, thread::spawn};

use p5_tetris::{
    bag_randomizer::BagRandomizer,
    board::Board,
    bot::{MultiBot, MultiPlayerBot, SingleBot, SinglePlayerBot},
    manager::GameManager,
    setting::SETTINGS,
    tetromino::TetrisAction,
};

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
    bot.update_with(&[m, p5_tetris::bot::TetrisAction::E]);
}

#[test]
fn can_clear_40_lines() {
    let config_path: PathBuf = "resources".into();
    let mut bot = MySinglePlayerBot::new(&config_path);

    // A second, external game driven with the exact same actions the bot plays.
    // It starts from the same config/seed as the bot's internal game, so the two
    // stay in lock-step and this manager can count the lines the bot clears.
    let (_tx, rx) = channel::<TetrisAction>();
    let (tx_outcome, _rx_outcome) = channel();
    let board = Board::new(SETTINGS.width, SETTINGS.height);
    let bag_randomizer = BagRandomizer::from_parts(SETTINGS.bag().into_iter(), SETTINGS.seed);
    let mut manager = GameManager::new(
        SETTINGS.gravity,
        SETTINGS.gravity_decrease,
        SETTINGS.lock_delay,
        rx,
        tx_outcome,
        board,
        bag_randomizer,
    );

    let mut lines_cleared = 0;
    for _ in 0..100_000 {
        let action = bot.get_move();
        bot.update_with(action);

        match manager.step(action) {
            Ok(outcome) => {
                lines_cleared += outcome.lines_cleared;
                if outcome.topped_out || lines_cleared >= 40 {
                    break;
                }
            }
            Err(_) => break,
        }
    }

    println!("Lines cleared: {}", lines_cleared);
    assert!(lines_cleared >= 40, "bot only cleared {} lines", lines_cleared);
}

#[test]
fn single_bot_test() {
    for _ in 0..20 {
        let mut bot = SingleBot::new(&Path::new("resources"));

        loop {
            let action = bot.get_move();
            bot.update_with(action);

            if bot.topped_out() {
                break;
            }
        }

        println!("Lines cleared: {}", bot.lines_cleared());
    }
}
