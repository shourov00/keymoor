#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("could not find a server named “{0}”")]
    Dns(String),
    #[error("could not connect to {0}: {1}")]
    Connect(String, String),
    #[error("{0} did not answer in time")]
    Timeout(String),
    #[error("the proxy refused the connection: {0}")]
    Proxy(String),
    #[error("the identity of {0} could not be confirmed")]
    HostKeyRejected(String),
    #[error("{host} has no algorithms in common with this app ({detail}). For old devices, turn on “legacy algorithms” for this host")]
    NoCommonAlgorithm { host: String, detail: String },
    #[error("{0} did not accept the login")]
    AuthFailed(String),
    #[error("cancelled")]
    Cancelled,
    #[error("the connection was lost: {0}")]
    Lost(String),
    /// Already worded by a caller; trying again could help.
    #[error("{0}")]
    Offline(String),
    #[error("the server refused: {0}")]
    Refused(String),
    #[error("{0}")]
    Ssh(russh::Error),
    #[error("{0}")]
    Sftp(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("{0}")]
    Key(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, NetError>;

impl From<russh::Error> for NetError {
    fn from(e: russh::Error) -> Self {
        match e {
            russh::Error::Disconnect | russh::Error::HUP | russh::Error::SendError | russh::Error::RecvError => {
                Self::Lost("the server closed it".into())
            }
            russh::Error::KeepaliveTimeout | russh::Error::InactivityTimeout => {
                Self::Lost("the server stopped responding".into())
            }
            russh::Error::IO(e) => Self::Lost(e.to_string()),
            russh::Error::ChannelOpenFailure(r) => Self::Refused(match r {
                russh::ChannelOpenFailure::AdministrativelyProhibited => "not allowed by the server's settings".into(),
                russh::ChannelOpenFailure::ConnectFailed => "the server could not reach the destination".into(),
                r => format!("{r:?}"),
            }),
            russh::Error::RequestDenied => Self::Refused("the request was denied".into()),
            e => Self::Ssh(e),
        }
    }
}
impl From<russh::SendError> for NetError {
    fn from(_: russh::SendError) -> Self {
        Self::Lost("the server closed it".into())
    }
}
impl NetError {
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Dns(_) | Self::Connect(..) | Self::Timeout(_) | Self::Lost(_) | Self::Offline(_) | Self::Io(_) | Self::Proxy(_))
    }
}
