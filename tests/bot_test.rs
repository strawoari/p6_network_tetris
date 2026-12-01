use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::Instant;

use p6_network_tetris::bot::bot::{
    BadMultiBotEmpty, MultiBot, MultiPlayerBot, SingleBot, SinglePlayerBot,
};
use p6_network_tetris::game::{
    bag_randomizer::BagRandomizer, board::Board, manager::GameManager, setting::SETTINGS,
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
    bot.update_with(&[m, TetrisAction::E]);
}

#[test]
fn can_clear_40_lines() {
    let config_path: PathBuf = "resources".into();
    let mut bot = MySinglePlayerBot::new(&config_path);

    // A second, external game driven with the exact same actions the bot plays.
    // It starts from the same config/seed as the bot's internal game, so the two
    // stay in lock-step and this manager can count the lines the bot clears.
    let (_tx, rx) = channel::<TetrisAction>();
    let board = Board::new(SETTINGS.width, SETTINGS.height);
    let bag_randomizer = BagRandomizer::from_parts(SETTINGS.bag().into_iter(), SETTINGS.seed);
    let mut manager = GameManager::new(
        SETTINGS.gravity,
        SETTINGS.gravity_decrease,
        SETTINGS.lock_delay,
        rx,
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
    assert!(
        lines_cleared >= 40,
        "bot only cleared {} lines",
        lines_cleared
    );
}

#[test]
fn single_bot_test() {
    for _ in 0..10 {
        let mut bot = SingleBot::new(&Path::new("resources"));

        let start = Instant::now();
        let mut moves: u32 = 0;

        loop {
            let action = bot.get_move();
            bot.update_with(action);
            moves += 1;

            if bot.topped_out() {
                break;
            }
        }

        println!("Lines cleared: {}", bot.lines_cleared());
        let duration = start.elapsed().as_secs_f32();
        println!(
            "  Perform {} moves in {} s. That is {} moves per second.",
            moves,
            duration,
            (moves as f32 / duration)
        );
    }
}

#[test]
fn multi_bot_test() {
    for _ in 0..5 {
        let config = Path::new("resources");
        let mut goodbot = MultiBot::new(config);
        let mut badbot = BadMultiBotEmpty::new(config);

        let start = Instant::now();
        let mut moves: u32 = 0;

        loop {
            let mut actions = [goodbot.get_move(), badbot.get_move()];
            goodbot.update_with(&actions);
            actions.reverse();
            badbot.update_with(&actions);

            moves += 1;

            if goodbot.topped_out().iter().any(|c| *c == true)
                || badbot.topped_out().iter().any(|c| *c == true)
            {
                break;
            }
        }

        assert!(goodbot.topped_out()[0] == badbot.topped_out()[1]);
        assert!(goodbot.topped_out()[1] == badbot.topped_out()[0]);
        assert!(goodbot.lines_cleared()[0] == badbot.lines_cleared()[1]);
        assert!(goodbot.lines_cleared()[1] == badbot.lines_cleared()[0]);

        println!("Good bot lines cleared: {}", goodbot.lines_cleared()[0]);
        println!("Bad bot lines cleared: {}", badbot.lines_cleared()[0]);
        let duration = start.elapsed().as_secs_f32();
        println!(
            "  Perform {} moves in {} s. That is {} moves per second.",
            moves,
            duration,
            (moves as f32 / duration)
        );
    }
}
