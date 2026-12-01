use axum::{
    Router, extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    }, response::IntoResponse, routing::get,
};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::broadcast::{self, Sender};

use crate::{
    bot::bot::TetrisAction,
    client::client::GameResult,
};

const MAX_MESSAGES: usize = 3;
const LOCAL_ADDR: &str = "127.0.0.1:1234";

pub enum ServerCmd {
    Queuing,
    GameStart {
        player: u32,
        seed: usize
    },
    GameOver(GameResult),
    Frame {
        frame: u32,
        p1_action: TetrisAction,
        p2_action: TetrisAction,
    },
}

struct Server {}

impl Server {
    #[tokio::main]
    pub async fn run() {
        let (tx, _rx) = broadcast::channel(MAX_MESSAGES);

        let app = Router::new()
            .route("/ws", get(Self::ws_handler))
            .with_state(tx.clone());

        // Bind to an address and run the server
        let listener = tokio::net::TcpListener::bind(LOCAL_ADDR).await.unwrap();
        println!("Listening on {}", LOCAL_ADDR);

        axum::serve(listener, app).await.unwrap();
    }

    /// Upgrade to websocket
    async fn ws_handler(
        ws: WebSocketUpgrade,
        State(tx): State<Sender<String>>,
    ) -> impl IntoResponse {
        ws.on_failed_upgrade(|error| eprintln!("Error upgrading websocket: {}", error))
            .on_upgrade(move |socket| Self::handle_socket(socket, tx))
    }

    async fn handle_socket(socket: WebSocket, tx: Sender<String>) {
        let (mut sender, _) = socket.split();
        let mut rx = tx.subscribe();

        tokio::spawn(async move {
            while let Ok(msg) = rx.recv().await {
                todo!();
            }
        });
    }
}
