use serde::{Deserialize, Serialize};

macro_rules! record {
    ($(#[$m:meta])* pub struct $n:ident { $($body:tt)* }) => {
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(feature = "ffi", derive(uniffi::Record))]
        #[serde(default)]
        $(#[$m])*
        pub struct $n { $($body)* }
    };
}
macro_rules! choice {
    ($(#[$m:meta])* pub enum $n:ident { $($body:tt)* }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
        #[serde(rename_all = "snake_case")]
        $(#[$m])*
        pub enum $n { $($body)* }
    };
}

choice! {
    #[cfg_attr(feature = "ffi", uniffi(name = "ItemKind"))]
    pub enum Kind {
        #[default]
        Host, Group, Identity, Key, Snippet, SnippetFolder, PortRule, KnownHost, Workspace, Theme,
        Setting,
        SessionLog, LogChunk,
        CloudAccount,
        /// This user's own credentials for a host that lives in a shared vault.
        CredentialOverride,
    }
}

choice! { #[cfg_attr(feature = "ffi", uniffi(name = "HostProtocol"))] pub enum Protocol { #[default] Ssh, Mosh, Telnet, Serial, Local } }
choice! { pub enum ProxyKind { #[default] Socks5, Http } }
choice! { pub enum CursorStyle { #[default] Block, Bar, Underline } }
choice! { pub enum RuleKind { #[default] Local, Remote, Dynamic } }
choice! { pub enum CloudProvider { #[default] Aws, DigitalOcean, Azure } }
choice! {
    pub enum KeyStorage {
        #[default]
        Vault,
        /// Created inside the Secure Enclave of one device; only the public half syncs.
        SecureEnclave,
        /// FIDO2 security key: the vault holds a handle that is useless without the hardware.
        SecurityKey,
    }
}

record! { pub struct EnvVar { pub name: String, pub value: String, } }

record! {
    /// Everything that can be set on a group and inherited by the hosts below it. `None` means
    /// "inherit".
    #[cfg_attr(feature = "ffi", uniffi(name = "ConnectionSettings"))]
    pub struct Settings {
        pub protocol: Option<Protocol>,
        pub port: Option<u16>,
        pub identity_id: Option<String>,
        pub username: Option<String>,
        pub password: Option<String>,
        pub key_id: Option<String>,
        /// Hosts to hop through, in order.
        pub jump_host_ids: Option<Vec<String>>,
        pub proxy_kind: Option<ProxyKind>,
        /// Empty string turns an inherited proxy off.
        pub proxy_host: Option<String>,
        pub proxy_port: Option<u16>,
        pub proxy_username: Option<String>,
        pub proxy_password: Option<String>,
        pub agent_forwarding: Option<bool>,
        /// Keys the server may use through agent forwarding, besides the one that logs in.
        pub agent_key_ids: Option<Vec<String>>,
        pub env: Option<Vec<EnvVar>>,
        pub startup_snippet_id: Option<String>,
        pub startup_command: Option<String>,
        /// Session name to attach to or create on every (re)connect.
        pub tmux_session: Option<String>,
        /// CLI coding agent started after login, e.g. `claude`.
        pub agent_command: Option<String>,
        pub mosh_command: Option<String>,
        pub mosh_ports: Option<String>,
        pub telnet_port: Option<u16>,
        pub telnet_username: Option<String>,
        pub telnet_password: Option<String>,
        pub sftp_path: Option<String>,
        pub keepalive_secs: Option<u32>,
        pub connect_timeout_secs: Option<u32>,
        pub auto_reconnect: Option<bool>,
        pub post_quantum: Option<bool>,
        /// Allows SHA-1 and CBC algorithms for old network gear.
        pub legacy_algorithms: Option<bool>,
        pub compression: Option<bool>,
        pub detect_os: Option<bool>,
        pub shell_integration: Option<bool>,
        pub record_sessions: Option<bool>,
        pub term_type: Option<String>,
        pub charset: Option<String>,
        pub theme_id: Option<String>,
        pub font_name: Option<String>,
        pub font_size: Option<f64>,
        pub cursor_style: Option<CursorStyle>,
        pub color_tag: Option<String>,
    }
}

record! {
    #[cfg_attr(feature = "ffi", uniffi(name = "SavedHost"))]
    pub struct Host {
        pub label: String,
        pub address: String,
        pub group_id: Option<String>,
        pub tags: Vec<String>,
        pub notes: String,
        pub favorite: bool,
        /// Detected operating system, or an icon the user picked.
        pub icon: Option<String>,
        pub sort_order: f64,
        /// Provider and instance this host was imported from; managed by the cloud import.
        pub external_id: Option<String>,
        pub serial_device: Option<String>,
        pub serial: Option<SerialSettings>,
        #[serde(flatten)]
        pub settings: Settings,
    }
}

record! {
    #[cfg_attr(feature = "ffi", uniffi(name = "HostGroup"))]
    pub struct Group {
        pub label: String,
        pub parent_id: Option<String>,
        pub icon: Option<String>,
        pub sort_order: f64,
        /// Cloud account that keeps this group's hosts up to date.
        pub cloud_account_id: Option<String>,
        #[serde(flatten)]
        pub settings: Settings,
    }
}

record! {
    pub struct SerialSettings {
        pub baud_rate: u32,
        pub data_bits: u8,
        pub stop_bits: u8,
        /// "none", "odd" or "even".
        pub parity: String,
        /// "none", "software" or "hardware".
        pub flow_control: String,
    }
}

record! {
    pub struct Identity {
        pub label: String,
        pub username: String,
        pub password: Option<String>,
        pub key_id: Option<String>,
    }
}

record! {
    pub struct SshKey {
        pub label: String,
        /// OpenSSH algorithm name, e.g. `ssh-ed25519`.
        pub algorithm: String,
        pub public_key: String,
        /// OpenSSH private key text. Empty for Secure Enclave keys.
        pub private_key: Option<String>,
        pub passphrase: Option<String>,
        pub certificate: Option<String>,
        pub storage: KeyStorage,
        /// Device a Secure Enclave key belongs to.
        pub device_id: Option<String>,
        pub enclave_tag: Option<String>,
        pub require_biometrics: bool,
    }
}

record! {
    pub struct Snippet {
        pub label: String,
        pub script: String,
        pub folder_id: Option<String>,
        pub tags: Vec<String>,
        pub target_host_ids: Vec<String>,
        /// Paste without pressing Return.
        pub paste_only: bool,
        pub sort_order: f64,
    }
}

record! { pub struct SnippetFolder { pub label: String, pub sort_order: f64, } }

record! {
    pub struct PortRule {
        pub label: String,
        pub kind: RuleKind,
        pub host_id: String,
        pub bind_address: String,
        pub bind_port: u16,
        /// Not used by dynamic rules.
        pub target_host: String,
        pub target_port: u16,
        /// Start whenever a session to the host opens.
        pub auto_start: bool,
    }
}

record! {
    pub struct KnownHost {
        /// `host` or `[host]:port`.
        pub address: String,
        pub algorithm: String,
        pub public_key: String,
        pub fingerprint: String,
    }
}

record! {
    pub struct WorkspacePane {
        pub host_id: Option<String>,
        pub title: String,
        pub working_directory: Option<String>,
        pub command: Option<String>,
    }
}

record! {
    #[cfg_attr(feature = "ffi", uniffi(name = "SavedWorkspace"))]
    pub struct Workspace {
        pub label: String,
        pub panes: Vec<WorkspacePane>,
        /// Split tree as JSON, owned by the app's layout code.
        pub layout: String,
        pub broadcast: bool,
        pub focus_mode: bool,
    }
}

record! {
    #[cfg_attr(feature = "ffi", uniffi(name = "TerminalTheme"))]
    pub struct Theme {
        pub name: String,
        pub is_dark: bool,
        /// `#RRGGBB`.
        pub foreground: String,
        pub background: String,
        pub cursor: String,
        pub selection: String,
        pub ansi: Vec<String>,
    }
}

record! {
    pub struct SessionLog {
        pub host_id: Option<String>,
        pub title: String,
        pub started_at: i64,
        pub ended_at: i64,
        pub device: String,
        /// As the device was called then.
        pub device_name: String,
        pub protocol: Option<Protocol>,
        pub username: Option<String>,
        pub byte_count: u64,
        /// Of a very long session only the end is kept.
        pub first_chunk: u32,
        pub chunk_count: u32,
        pub bookmarked: bool,
        pub comment: String,
        pub columns: u16,
        pub rows: u16,
    }
}

record! {
    pub struct CloudAccount {
        pub label: String,
        pub provider: CloudProvider,
        pub region: String,
        /// AWS access key ID, or Azure client ID.
        pub client_id: String,
        /// AWS secret key, Azure client secret, or DigitalOcean token.
        pub secret: Option<String>,
        pub tenant_id: String,
        pub subscription_id: String,
        pub use_private_ip: bool,
        pub group_id: Option<String>,
    }
}

record! {
    pub struct CredentialOverride {
        pub username: Option<String>,
        pub password: Option<String>,
        pub key_id: Option<String>,
        pub identity_id: Option<String>,
    }
}
