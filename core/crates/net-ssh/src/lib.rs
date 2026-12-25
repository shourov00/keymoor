#[cfg(any(test, target_arch = "wasm32"))]
mod alive;
mod agent;
mod client;
mod error;
mod forward;
pub mod here;
mod mosh;
pub mod rt;
pub mod keys;
mod pty;
mod session;
mod sftp;
mod signer;
mod telnet;
mod transfer;
mod transport;

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod local;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod serial;

pub use agent::{AgentKey, BuiltInAgent};
pub use client::{
    Credential, ExecOutput, ExecStream, HostKeyInfo, HostKeyStatus, HostSpec, KeyboardPrompt, KnownKey, Prompter, Route, SshConnection,
    SshOptions, StepKind, WeakConnection,
};
pub use error::{NetError, Result};
#[cfg(not(target_arch = "wasm32"))]
pub use forward::listen;
pub use forward::{Connector, ForwardKind, ForwardRule, ForwardState, ForwardStats, Tunnel};
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
pub use local::open_local;
#[cfg(not(target_arch = "wasm32"))]
pub use mosh::connect_mosh;
pub use mosh::{open_mosh, MoshOptions};
pub use pty::{persistent_command, LocalOptions, PtyEvent, PtyInput, PtySize, PtyStream, SerialOptions, ShellOptions};
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
pub use serial::{open_serial, serial_ports};
pub use session::{Opener, SessionEvents, SessionState, TerminalSession};
pub use sftp::{DiskSpace, FileEntry, FileKind, SftpClient};
pub use signer::{ExternalSigner, SignatureParts};
pub use telnet::{open_telnet, TelnetOptions};
pub use transfer::{copy_between, Conflict, ConflictInfo, Endpoint, FailedFile, Outside, Progress, TransferControl, TransferObserver, TransferReport};
#[cfg(target_arch = "wasm32")]
pub use transport::{set_dialer, Dialer};
pub use transport::{BoxStream, ProxyKind, ProxySpec, Stream};

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!();
