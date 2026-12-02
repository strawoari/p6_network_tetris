use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("Cannot parse this server command")]
    ParseServerCmdError,
    #[error("Cannot parse this client command")]
    ParseClientCmdError,
    #[error("Cannot parse this tetris action")]
    ParseTetrisActionError,
}
