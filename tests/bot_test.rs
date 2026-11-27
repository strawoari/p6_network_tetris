use std::path::PathBuf;
use std::{sync::mpsc::channel, thread::spawn};

use p5_tetris::{
    bag_randomizer::BagRandomizer,
    board::Board,
    bot::{GoodBot, MultiPlayerBot, MyBot, SimulatorBot, SinglePlayerBot},
    manager::GameManager,
    setting::SETTINGS,
    tetromino::TetrisAction,
};
use rand::random;

pub type MySinglePlayerBot = MyBot;
pub type MyMultiPlayerBot = GoodBot;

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

        match manager.step((&action).into()) {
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
        let seed = random(); // random seed
        let (tx, rx) = channel();
        let (tx_outcome, rx_outcome) = channel();
        let board = Board::new(10, 20);
        let bag_randomizer = BagRandomizer::from_parts(SETTINGS.bag().into_iter(), seed);
        let mut manager = GameManager::new(20, 10, 15, rx, tx_outcome, board, bag_randomizer);

        let handle = spawn(move || manager.run());

        let mut bot = SimulatorBot::new();

        loop {
            // The manager thread exits once the game tops out, after which the
            // channel is disconnected; stop instead of panicking on send.
            if tx.send(p5_tetris::tetromino::TetrisAction::S).is_err() {
                break;
            }
            let Ok(outcome) = rx_outcome.recv() else {
                break;
            };
            // println!("{:?}", outcome.1);

            if outcome.1.topped_out {
                break;
            }
            let action = bot.get_move(&outcome.0);
            if tx.send((&action).into()).is_err() {
                break;
            }
        }

        let lines_cleared = handle.join().unwrap().unwrap();
        println!("Lines cleared: {}", lines_cleared);
    }
}
