// #[test]
// fn pairs_the_two_longest_waiting_clients() {
//     let pending = [true, true, true, true];
//     assert_eq!(
//         first_pending_pair(pending.len(), |i| pending[i]),
//         Some((0, 1))
//     );
// }

// #[test]
// fn skips_clients_that_are_not_pending() {
//     let pending = [false, true, false, true];
//     assert_eq!(
//         first_pending_pair(pending.len(), |i| pending[i]),
//         Some((1, 3))
//     );
// }

// #[test]
// fn needs_two_pending_clients() {
//     let pending = [false, true, false];
//     assert_eq!(first_pending_pair(pending.len(), |i| pending[i]), None);
//     assert_eq!(first_pending_pair(0, |_| true), None);
// }
