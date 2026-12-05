use p6_network_tetris::server::server::{ServerConfig, ServerMode};

#[tokio::test]
async fn server_local_test() {
    // Run this test then use `websocat ws://127.0.0.1:1234/ws`
    // to connect (installation: `cargo install websocat`).
    // Then try different commands
    // let server = AsyncServer::new();
    // server.launch();
    let mode = ServerMode::Async;
    mode.launch(ServerConfig::default()).await.unwrap();
}
