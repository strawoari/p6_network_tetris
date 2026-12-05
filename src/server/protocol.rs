#[derive(Debug)]
pub enum ProtocolError {
    ParseServerCmdError,
    ParseClientCmdError,
    ParseTetrisActionError,
    ParseLeaderboardError,
    ServerSendingMsgError,
    ServerReceivingMsgError,
    ClientSendingMsgError,
    ClientReceivingMsgError,
    ConnectionError,
}

/// Must not block!
pub trait NonBlockingSender {
    fn send(&self, msg: String) -> Result<(), ProtocolError>;
}

/// Must not block!
/// Err(): connection is broken
/// Ok(Some()): received some message
/// Ok(None): not receive any message at current moment
pub trait NonBlockingReceiver {
    fn try_recv(&mut self) -> Result<Option<String>, ProtocolError>;
}
