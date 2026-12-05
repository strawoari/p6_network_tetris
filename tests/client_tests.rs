use p6_network_tetris::{
    bot::bot::{MultiBot, MultiPlayerBot},
    client::client::Client,
    game::setting::RESOURCES_DIR,
};

#[tokio::test]
#[ignore = "need a running server"]
async fn client_test() {
    let mut client = Client::register("addr", "client_1").await.unwrap();
    let connection = client.matchmake().unwrap();
    let mut bot = MultiBot::new(RESOURCES_DIR.get().unwrap().as_path());
    let result = connection.play(bot).await.unwrap();
}
