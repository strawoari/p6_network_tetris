#[derive(Debug)]
pub enum ProtocolError {
    ParseServerCmdError,
    ParseClientCmdError,
    ParseTetrisActionError,
    ServerSendingMsgError,
    ServerReceivingMsgError,
    ClientSendingMsgError,
    ClientReceivingMsgError,
}
