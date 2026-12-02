use p6_network_tetris::{client::client::GameResult, server::leaderboard::Leaderboard};

#[test]
fn leaderboard_register_test() {
    let mut leaderboard = Leaderboard::new();
    
    let p1 = String::from("player1");
    let p2 = String::from("player2");

    leaderboard.register(p1.clone()).unwrap();
    assert!(leaderboard.register(p1.clone()).is_err());
    leaderboard.register(p2.clone()).unwrap();

    println!("{}", leaderboard.show(100));
    println!("{}", leaderboard.show(1));
}

#[test]
fn leaderboard_no_duplicate_name_test() {
    let mut leaderboard = Leaderboard::new();
    
    let p1 = String::from("player1");
    let p2 = String::from("player2");

    leaderboard.register(p1.clone()).unwrap();
    assert!(leaderboard.register(p1.clone()).is_err());
    leaderboard.register(p2.clone()).unwrap();

    // cannot update same player
    assert!(leaderboard.update([p1.as_str(), p1.as_str()], [GameResult::Win, GameResult::Lose]).is_err());
    // cannot have 2 winner or loser
    assert!(leaderboard.update([p1.as_str(), p2.as_str()], [GameResult::Win, GameResult::Win]).is_err());
    assert_eq!("0 player1 0 0 0 0\n1 player2 0 0 0 0\n", leaderboard.show(2));


    leaderboard.update([p1.as_str(), p2.as_str()], [GameResult::Draw, GameResult::Draw]).unwrap();
    assert_eq!("0 player1 0 0 0 1\n1 player2 0 0 0 1\n", leaderboard.show(2));
    leaderboard.update([p1.as_str(), p2.as_str()], [GameResult::Win, GameResult::Lose]).unwrap();
    assert_eq!("0 player1 16 1 0 1\n1 player2 -16 0 1 1\n", leaderboard.show(2));

    leaderboard.update([p1.as_str(), p2.as_str()], [GameResult::Win, GameResult::Lose]).unwrap();
    println!("{}", leaderboard.show(2));
}


