use std::sync::mpsc::channel;

use p5_tetris::{
    bag_randomizer::BagRandomizer, board::Board, manager::GameManager, setting::SETTINGS,
    tetromino::TetrisAction,
};

#[test]
fn test_manager() {
    let (tx, rx) = channel::<TetrisAction>();
    let (tx_outcome, rx_outcome) = channel();

    let bag_randomizer = BagRandomizer::from_parts(SETTINGS.bag().into_iter(), SETTINGS.seed);
    let board = Board::new(10, 20);

    let mut manager = GameManager::new(20, 10, 15, rx, tx_outcome, board, bag_randomizer);
    
    manager.step(TetrisAction::H);
    manager.step(TetrisAction::H);
    manager.step(TetrisAction::H);
    manager.show();

}

#[test]
fn test_manager_auto_runner() {
    let (tx, rx) = channel::<TetrisAction>();
    let (tx_outcome, rx_outcome) = channel();

    let bag_randomizer = BagRandomizer::from_parts(SETTINGS.bag().into_iter(), SETTINGS.seed);
    let board = Board::new(10, 20);

    let mut manager = GameManager::new(20, 10, 15, rx, tx_outcome, board, bag_randomizer);

    let handle = std::thread::spawn(move || {
        manager.auto_run().unwrap();
        manager.show();
    });

    tx.send(TetrisAction::H).unwrap();
    tx.send(TetrisAction::H).unwrap();
    tx.send(TetrisAction::H).unwrap();
    tx.send(TetrisAction::Q).unwrap();
    handle.join().unwrap();
}

#[test]
fn test_manager_gravity() {
    let bag = SETTINGS.bag();

    let (tx, rx) = channel::<TetrisAction>();
    let (tx_outcome, rx_outcome) = channel();

    let seed: [u8; 16] = [6, 7, 6, 7, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4];
    let bag_randomizer = BagRandomizer::from_parts(bag.into_iter(), seed);
    let board = Board::new(10, 20);

    let mut manager = GameManager::new(5, 2, 15, rx, tx_outcome, board, bag_randomizer);

    let handle = std::thread::spawn(move || {
        manager.show_with_tetromino();
        manager.auto_run().unwrap();
        manager.show_with_tetromino();
    });

    tx.send(TetrisAction::E).unwrap();
    tx.send(TetrisAction::E).unwrap();
    tx.send(TetrisAction::E).unwrap();
    tx.send(TetrisAction::E).unwrap();
    tx.send(TetrisAction::E).unwrap();

    tx.send(TetrisAction::E).unwrap();
    tx.send(TetrisAction::E).unwrap();
    tx.send(TetrisAction::E).unwrap();
    tx.send(TetrisAction::E).unwrap();
    tx.send(TetrisAction::E).unwrap();

    tx.send(TetrisAction::Q).unwrap();
    handle.join().unwrap();
}

#[test]
fn test_manager_rotate() {
    let bag = SETTINGS.bag();

    let (tx, rx) = channel::<TetrisAction>();
    let (tx_outcome, rx_outcome) = channel();

    let seed: [u8; 16] = [6, 7, 6, 7, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4];
    let bag_randomizer = BagRandomizer::from_parts(bag.into_iter(), seed);
    let board = Board::new(10, 20);

    let mut manager = GameManager::new(20, 10, 15, rx, tx_outcome, board, bag_randomizer);

    let handle = std::thread::spawn(move || {
        manager.auto_run().unwrap();
        manager.show_with_tetromino();
    });

    tx.send(TetrisAction::D).unwrap();
    tx.send(TetrisAction::D).unwrap();
    tx.send(TetrisAction::H).unwrap();
    tx.send(TetrisAction::Q).unwrap();
    handle.join().unwrap();
}
