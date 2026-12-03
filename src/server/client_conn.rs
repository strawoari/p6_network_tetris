use tokio::sync::broadcast::{Receiver, Sender};

pub struct ClientConn {
    username: String,
    tx: Sender<String>,
    rx: Receiver<String>,
}

impl ClientConn {
    pub fn username(&self) -> &str {
        &self.username
    }
}
