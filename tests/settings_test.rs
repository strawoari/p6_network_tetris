use p6_network_tetris::game::{
    setting::SETTINGS,
    tetromino::{Position, Rotation, TetrominoState, TetrominoType},
};

#[test]
fn settings_states_test() {
    // println!("States: {:#?}", SETTINGS.__states());
    let l_state_right = TetrominoState(vec![
        Position { x: 0, y: 1 },
        Position { x: 0, y: 0 },
        Position { x: 0, y: -1 },
        Position { x: 1, y: -1 },
    ]);
    assert_eq!(
        &l_state_right,
        SETTINGS.state(&TetrominoType::L, &Rotation::Right)
    )
}

#[test]
fn settings_wall_kicks_test() {
    // println!("States: {:#?}", SETTINGS.__wall_kicks());
    let normal_wall_kick_right = vec![
        Position { x: 0, y: 0 },
        Position { x: 1, y: 0 },
        Position { x: 1, y: -1 },
        Position { x: 0, y: 2 },
        Position { x: 1, y: 2 },
    ];
    assert_eq!(
        &normal_wall_kick_right,
        SETTINGS.wall_kick(&TetrominoType::L, &Rotation::Right)
    )
}
