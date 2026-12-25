use crate::agent::{AgentKey, BuiltInAgent};
use crate::forward::RemoteForwards;
use crate::pty::{open_shell, PtyStream, ShellOptions};
use crate::signer::SignerAdapter;
use crate::transport::{dial, BoxStream};
use crate::{keys, NetError, ProxySpec, Result, SftpClient};
use async_trait::async_trait;
use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse as Kbd, Msg};
use russh::keys::{Algorithm, HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{cipher, compression, kex, mac, Channel, ChannelMsg, MethodKind, MethodSet, Preferred};
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use parking_lot::Mutex;
use std::time::Duration;
use tokio::sync::watch;

/// One way to log in, tried in order.
#[derive(Clone)]
pub enum Credential {
    Password(String),
    Key(AgentKey),
    SystemAgent(std::path::PathBuf),
}

#[derive(Clone, Debug)]
pub struct KnownKey {
    /// OpenSSH public key line.
    pub public_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum HostKeyStatus {
    New,
    /// Different from the key(s) on record: either the server was reinstalled or someone is
    /// intercepting the connection.
    Changed { known_fingerprints: Vec<String> },
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct HostKeyInfo {
    pub address: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
    pub public_key: String,
    pub status: HostKeyStatus,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct KeyboardPrompt {
    pub text: String,
    pub echo: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Connecting,
    Handshake,
    Authenticating,
    Authenticated,
    Note,
}

#[async_trait]
pub trait Prompter: Send + Sync {
    /// Return true to trust the key (and remember it).
    async fn verify_host_key(&self, info: HostKeyInfo) -> bool;
    /// `None` cancels. `failed` is true when the previous answer was wrong.
    async fn username(&self, host: String) -> Option<String>;
    async fn password(&self, user: String, host: String, failed: bool) -> Option<String>;
    async fn keyboard_interactive(&self, name: String, instructions: String, prompts: Vec<KeyboardPrompt>) -> Option<Vec<String>>;
    fn banner(&self, _text: String) {}
    fn step(&self, _kind: StepKind, _text: String) {}
}

#[derive(Clone, Debug)]
pub struct SshOptions {
    pub connect_timeout: Duration,
    /// Zero turns keep-alives off.
    pub keepalive: Duration,
    pub post_quantum: bool,
    pub legacy_algorithms: bool,
    pub compression: bool,
}

impl Default for SshOptions {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(15),
            keepalive: Duration::from_secs(30),
            post_quantum: true,
            legacy_algorithms: false,
            compression: false,
        }
    }
}

#[derive(Clone)]
pub struct HostSpec {
    pub label: String,
    pub address: String,
    pub port: u16,
    pub username: Option<String>,
    pub credentials: Vec<Credential>,
    pub known_keys: Vec<KnownKey>,
    pub options: SshOptions,
}

/// How to reach a server: hops in order, the last being the destination.
#[derive(Clone)]
pub struct Route {
    pub hops: Vec<HostSpec>,
    pub proxy: Option<ProxySpec>,
    /// Keys offered to the destination when agent forwarding is on.
    pub agent: Option<Arc<BuiltInAgent>>,
}

/// An authenticated SSH connection. Cheap to clone; shells, transfers and tunnels share it. It
/// closes when the last clone is dropped.
#[derive(Clone)]
pub struct SshConnection {
    inner: Arc<Inner>,
}

#[derive(Clone, Default)]
pub struct WeakConnection(std::sync::Weak<Inner>);
impl WeakConnection {
    pub fn upgrade(&self) -> Option<SshConnection> {
        self.0.upgrade().map(|inner| SshConnection { inner }).filter(|c| !c.is_closed())
    }
}

struct Inner {
    handle: Handle<Client>,
    software: Arc<Mutex<String>>,
    closed: watch::Receiver<Option<String>>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    remote_forwards: Arc<RemoteForwards>,
    has_agent: bool,
    username: String,
    /// The hop this one runs through.
    _via: Option<SshConnection>,
}

pub(crate) struct Client {
    spec: HostSpec,
    prompter: Arc<dyn Prompter>,
    agent: Option<Arc<BuiltInAgent>>,
    remote_forwards: Arc<RemoteForwards>,
    /// Set while waiting for the user, so their thinking time is not a connection timeout.
    asking: Arc<AtomicBool>,
    accepted: Option<PublicKey>,
    rejected: Arc<AtomicBool>,
    closed: watch::Sender<Option<String>>,
    software: Arc<Mutex<String>>,
}

impl client::Handler for Client {
    type Error = NetError;

    async fn kex_done(&mut self, _: Option<&[u8]>, names: &russh::Names, session: &mut client::Session) -> Result<()> {
        // Called again on every re-key.
        if self.software.lock().is_empty() {
            self.prompter.step(StepKind::Note, format!("Encrypted with {}, keys agreed with {}", names.client_cipher.as_ref(), names.kex.as_ref()));
        }
        *self.software.lock() = String::from_utf8_lossy(session.remote_sshid()).trim_start_matches("SSH-2.0-").to_owned();
        Ok(())
    }

    async fn auth_banner(&mut self, banner: &str, _: &mut client::Session) -> Result<()> {
        self.prompter.banner(banner.to_owned());
        Ok(())
    }

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool> {
        let key = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(c) => PublicKey::new(c.public_key().clone(), ""),
        };
        // Called again on every re-key.
        if let Some(k) = &self.accepted {
            return Ok(k.key_data() == key.key_data());
        }
        let known: Vec<_> = self.spec.known_keys.iter().filter_map(|k| keys::parse_public(&k.public_key).ok()).collect();
        let ok = known.iter().any(|k| k.key_data() == key.key_data()) || {
            let info = HostKeyInfo {
                address: self.spec.address.clone(),
                port: self.spec.port,
                algorithm: key.algorithm().as_str().to_owned(),
                fingerprint: keys::fingerprint(&key),
                public_key: key.to_openssh().map_err(|e| NetError::Key(e.to_string()))?,
                status: if known.is_empty() {
                    HostKeyStatus::New
                } else {
                    HostKeyStatus::Changed { known_fingerprints: known.iter().map(keys::fingerprint).collect() }
                },
            };
            self.asking.store(true, Ordering::SeqCst);
            let ok = self.prompter.verify_host_key(info).await;
            self.asking.store(false, Ordering::SeqCst);
            ok
        };
        if ok {
            self.accepted = Some(key);
        } else {
            self.rejected.store(true, Ordering::SeqCst);
        }
        Ok(ok)
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: Channel<Msg>,
        address: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<()> {
        match self.remote_forwards.find(address, port) {
            Some(f) => {
                reply.accept().await;
                f.serve(channel.into_stream());
            }
            None => reply.reject(russh::ChannelOpenFailure::AdministrativelyProhibited).await,
        }
        Ok(())
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        channel: Channel<Msg>,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<()> {
        // Only when this app offered it: a server must not reach the agent uninvited.
        match self.agent.clone() {
            Some(agent) => {
                reply.accept().await;
                crate::rt::spawn(async move {
                    let _ = agent.serve(channel.into_stream()).await;
                });
            }
            None => reply.reject(russh::ChannelOpenFailure::AdministrativelyProhibited).await,
        }
        Ok(())
    }

    async fn disconnected(&mut self, reason: client::DisconnectReason<NetError>) -> Result<()> {
        let text = match &reason {
            client::DisconnectReason::ReceivedDisconnect(d) => d.message.clone(),
            client::DisconnectReason::Error(e) => e.to_string(),
        };
        self.closed.send_replace(Some(text));
        match reason {
            client::DisconnectReason::ReceivedDisconnect(_) => Ok(()),
            client::DisconnectReason::Error(e) => Err(e),
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.closed.send_if_modified(|c| {
            let first = c.is_none();
            c.get_or_insert_with(|| "the connection closed".into());
            first
        });
    }
}

fn config(spec: &HostSpec) -> client::Config {
    let o = &spec.options;
    let mut p = Preferred::DEFAULT;
    if !o.post_quantum {
        let pq = [
            kex::MLKEM768X25519_SHA256,
            kex::SNTRUP761X25519_SHA512,
            kex::SNTRUP761X25519_SHA512_OPENSSH,
            kex::MLKEM768NISTP256_SHA256,
            kex::MLKEM1024NISTP384_SHA384,
        ];
        p.kex.to_mut().retain(|k| !pq.contains(k));
    }
    let ec = [kex::ECDH_SHA2_NISTP256, kex::ECDH_SHA2_NISTP384, kex::ECDH_SHA2_NISTP521];
    p.kex.to_mut().extend(ec);
    // `ssh-rsa` with SHA-1 is broken; only old gear needs it.
    p.key.to_mut().retain(|a| *a != Algorithm::Rsa { hash: None });
    if o.legacy_algorithms {
        p.kex.to_mut().extend([kex::DH_GEX_SHA1, kex::DH_G14_SHA1, kex::DH_G1_SHA1]);
        p.cipher.to_mut().extend([cipher::AES_256_CBC, cipher::AES_192_CBC, cipher::AES_128_CBC, cipher::TRIPLE_DES_CBC]);
        p.mac.to_mut().extend([mac::HMAC_SHA1_ETM, mac::HMAC_SHA1]);
        p.key.to_mut().push(Algorithm::Rsa { hash: None });
    }
    // Ask for the kinds of key already on record first, or a server with several keys would look
    // as if its key had changed.
    let known: Vec<_> =
        spec.known_keys.iter().filter_map(|k| keys::parse_public(&k.public_key).ok()).map(|k| k.algorithm()).collect();
    p.key.to_mut().sort_by_key(|a| {
        !known.iter().any(|k| k == a || matches!((k, a), (Algorithm::Rsa { .. }, Algorithm::Rsa { .. })))
    });
    p.compression = Cow::Owned(match o.compression {
        true => vec![compression::ZLIB_LEGACY, compression::ZLIB, compression::NONE],
        false => vec![compression::NONE],
    });
    client::Config {
        preferred: p,
        window_size: 8 << 20,
        channel_buffer_size: 64,
        // In the browser `alive` does it.
        keepalive_interval: (!o.keepalive.is_zero() && !cfg!(target_arch = "wasm32")).then_some(o.keepalive),
        keepalive_max: 3,
        nodelay: true,
        gex: client::GexParams::new(2048, 4096, 8192).unwrap_or_default(),
        ..Default::default()
    }
}

impl SshConnection {
    pub async fn connect(route: &Route, prompter: Arc<dyn Prompter>) -> Result<Self> {
        let mut via: Option<SshConnection> = None;
        let last = route.hops.len().checked_sub(1).ok_or_else(|| NetError::Other("no server given".into()))?;
        for (i, hop) in route.hops.iter().enumerate() {
            let timeout = hop.options.connect_timeout;
            let name = format!("{}:{}", hop.address, hop.port);
            let stream: BoxStream = match &via {
                None => {
                    let how = route.proxy.as_ref().map(|p| format!(" through proxy {}:{}", p.host, p.port)).unwrap_or_default();
                    prompter.step(StepKind::Connecting, format!("Connecting to {name}{how}"));
                    dial(&hop.address, hop.port, route.proxy.as_ref(), timeout).await?
                }
                Some(c) => {
                    prompter.step(StepKind::Connecting, format!("Connecting to {name} through {}", route.hops[i - 1].label));
                    let open = c.inner.handle.channel_open_direct_tcpip(&*hop.address, hop.port as u32, "127.0.0.1", 0);
                    let ch = crate::rt::timeout(timeout, open).await.map_err(|_| NetError::Timeout(name.clone()))?;
                    Box::new(ch.map_err(|e| NetError::Connect(name.clone(), NetError::from(e).to_string()))?.into_stream())
                }
            };
            let agent = if i == last { route.agent.clone() } else { None };
            via = Some(Self::handshake(stream, hop, agent, prompter.clone(), via.take()).await?);
        }
        Ok(via.expect("at least one hop"))
    }

    async fn handshake(
        stream: BoxStream,
        spec: &HostSpec,
        agent: Option<Arc<BuiltInAgent>>,
        prompter: Arc<dyn Prompter>,
        via: Option<SshConnection>,
    ) -> Result<Self> {
        #[cfg(target_arch = "wasm32")]
        let (stream, scissors) = crate::alive::cuttable(stream);
        let (closed_tx, closed) = watch::channel(None);
        let remote_forwards = Arc::new(RemoteForwards::default());
        let (asking, rejected) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let has_agent = agent.is_some();
        let software = Arc::new(Mutex::new(String::new()));
        let handler = Client {
            spec: spec.clone(),
            prompter: prompter.clone(),
            agent,
            remote_forwards: remote_forwards.clone(),
            asking: asking.clone(),
            accepted: None,
            rejected: rejected.clone(),
            closed: closed_tx,
            software: software.clone(),
        };
        let connect = client::connect_stream(Arc::new(config(spec)), stream, handler);
        tokio::pin!(connect);
        let mut idle = Duration::ZERO;
        let tick = Duration::from_millis(250);
        let handle = loop {
            match crate::rt::timeout(tick, &mut connect).await {
                Ok(r) => break r,
                Err(_) if asking.load(Ordering::SeqCst) => idle = Duration::ZERO,
                Err(_) => {
                    idle += tick;
                    if idle >= spec.options.connect_timeout {
                        return Err(NetError::Timeout(spec.address.clone()));
                    }
                }
            }
        };
        let mut handle = handle.map_err(|e| match e {
            _ if rejected.load(Ordering::SeqCst) => NetError::HostKeyRejected(spec.address.clone()),
            NetError::Ssh(russh::Error::NoCommonAlgo { kind, theirs, .. }) => NetError::NoCommonAlgorithm {
                host: spec.address.clone(),
                detail: format!("{kind:?}: the server offers {}", theirs.join(", ")),
            },
            e => e,
        })?;
        prompter.step(StepKind::Handshake, format!("Secure connection to {} established", spec.address));
        let username = authenticate(&mut handle, spec, &*prompter).await?;
        prompter.step(StepKind::Authenticated, format!("Logged in to {} as {username}", spec.address));
        let connection =
            Self { inner: Arc::new(Inner { handle, software, closed, remote_forwards, has_agent, username, _via: via }) };
        #[cfg(target_arch = "wasm32")]
        if !spec.options.keepalive.is_zero() {
            let weak = connection.downgrade();
            crate::alive::watch(spec.options.keepalive, scissors, move || {
                let c = weak.upgrade()?;
                Some(async move { drop(c.inner.handle.send_ping().await) })
            });
        }
        Ok(connection)
    }

    pub fn server_software(&self) -> String {
        self.inner.software.lock().clone()
    }
    pub fn downgrade(&self) -> WeakConnection {
        WeakConnection(Arc::downgrade(&self.inner))
    }
    pub fn username(&self) -> &str {
        &self.inner.username
    }
    pub fn is_closed(&self) -> bool {
        self.inner.closed.borrow().is_some() || self.inner.handle.is_closed()
    }
    pub async fn closed(&self) -> String {
        let mut rx = self.inner.closed.clone();
        let reason = rx.wait_for(|c| c.is_some()).await.ok().and_then(|c| c.clone());
        reason.unwrap_or_else(|| "the connection closed".into())
    }
    pub async fn is_alive(&self, timeout: Duration) -> bool {
        let answered = matches!(crate::rt::timeout(timeout, self.inner.handle.send_ping()).await, Ok(Ok(())));
        answered && !self.is_closed()
    }
    pub async fn disconnect(&self) {
        let _ = self.inner.handle.disconnect(russh::Disconnect::ByApplication, "", "").await;
    }

    pub(crate) fn handle(&self) -> &Handle<Client> {
        &self.inner.handle
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn remote_forwards(&self) -> &Arc<RemoteForwards> {
        &self.inner.remote_forwards
    }
    pub(crate) fn has_agent(&self) -> bool {
        self.inner.has_agent
    }

    pub async fn open_shell(&self, options: &ShellOptions) -> Result<PtyStream> {
        open_shell(self, options).await
    }

    pub async fn open_port(&self, port: u16) -> Result<impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin> {
        Ok(self.inner.handle.channel_open_direct_tcpip("127.0.0.1", port.into(), "127.0.0.1", 0).await?.into_stream())
    }

    pub async fn open_sftp(&self) -> Result<SftpClient> {
        SftpClient::open(self, None).await
    }
    /// Starts the SFTP server with a command of the user's choice, such as
    /// `sudo -n /usr/lib/openssh/sftp-server` to manage files as root.
    pub async fn open_sftp_with(&self, command: &str) -> Result<SftpClient> {
        SftpClient::open(self, Some(command)).await
    }

    /// Runs a command without a terminal. Output beyond `limit` bytes is cut off.
    pub async fn exec(&self, command: &str, input: &[u8], limit: usize) -> Result<(Option<u32>, Vec<u8>)> {
        let mut ch = self.inner.handle.channel_open_session().await?;
        ch.exec(true, command).await?;
        if !input.is_empty() {
            ch.data(input).await?;
        }
        ch.eof().await?;
        let (mut out, mut code) = (vec![], None);
        while let Some(m) = ch.wait().await {
            match m {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                    let room = limit.saturating_sub(out.len());
                    out.extend_from_slice(&data[..data.len().min(room)]);
                }
                ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                ChannelMsg::Failure => return Err(NetError::Refused("the server does not run commands".into())),
                _ => {}
            }
        }
        Ok((code, out))
    }

    /// Runs a command and hands over what it prints while it runs. Call
    /// [`ExecStream::close`] when it is not needed any more: the server is not told otherwise.
    pub async fn exec_stream(&self, command: &str) -> Result<ExecStream> {
        let ch = self.inner.handle.channel_open_session().await?;
        ch.exec(true, command).await?;
        Ok(ExecStream { ch, code: None, connection: self.clone() })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ExecOutput {
    Out(Vec<u8>),
    Err(Vec<u8>),
}
pub struct ExecStream {
    ch: russh::Channel<russh::client::Msg>,
    code: Option<u32>,
    connection: SshConnection,
}
impl ExecStream {
    /// Nothing once the command has ended; an error if the connection is gone.
    pub async fn next(&mut self) -> Result<Option<ExecOutput>> {
        while let Some(m) = self.ch.wait().await {
            match m {
                ChannelMsg::Data { data } => return Ok(Some(ExecOutput::Out(data.to_vec()))),
                ChannelMsg::ExtendedData { data, .. } => return Ok(Some(ExecOutput::Err(data.to_vec()))),
                ChannelMsg::ExitStatus { exit_status } => self.code = Some(exit_status),
                ChannelMsg::Failure => return Err(NetError::Refused("the server does not run commands".into())),
                _ => {}
            }
        }
        if self.code.is_none() && self.connection.is_closed() {
            return Err(NetError::Lost(self.connection.closed().await));
        }
        Ok(None)
    }
    pub fn exit_code(&self) -> Option<u32> {
        self.code
    }
    pub async fn finish_input(&mut self) {
        let _ = self.ch.eof().await;
    }
    pub async fn write(&mut self, data: &[u8]) -> Result<()> {
        Ok(self.ch.data(data).await?)
    }
    pub async fn close(&self) {
        let _ = self.ch.close().await;
    }
}

struct Auth<'a> {
    handle: &'a mut Handle<Client>,
    user: String,
    host: String,
    methods: MethodSet,
    prompter: &'a dyn Prompter,
    /// A partially accepted login moves on to the next factor.
    partial: bool,
}

async fn authenticate(handle: &mut Handle<Client>, spec: &HostSpec, prompter: &dyn Prompter) -> Result<String> {
    let user = match spec.username.clone().filter(|u| !u.is_empty()) {
        Some(u) => u,
        None => prompter.username(spec.label.clone()).await.ok_or(NetError::Cancelled)?,
    };
    prompter.step(StepKind::Authenticating, format!("Logging in as {user}"));
    // Asking for nothing reveals what the server accepts (and is enough for Tailscale SSH).
    let methods = match handle.authenticate_none(&*user).await? {
        AuthResult::Success => return Ok(user),
        AuthResult::Failure { remaining_methods, .. } => remaining_methods,
    };
    let mut a = Auth { handle, user, host: spec.address.clone(), methods, prompter, partial: false };
    for c in &spec.credentials {
        if a.try_credential(c).await? {
            return Ok(a.user);
        }
    }
    let saved = spec.credentials.iter().find_map(|c| match c {
        Credential::Password(p) => Some(p.clone()),
        _ => None,
    });
    a.ask(saved).await
}

impl Auth<'_> {
    fn allows(&self, m: MethodKind) -> bool {
        self.methods.contains(&m)
    }
    fn done(&mut self, r: AuthResult) -> bool {
        match r {
            AuthResult::Success => true,
            AuthResult::Failure { remaining_methods, partial_success } => {
                self.methods = remaining_methods;
                if partial_success {
                    self.partial = true;
                    self.prompter.step(StepKind::Note, "Accepted; the server wants another factor".into());
                }
                false
            }
        }
    }

    async fn try_credential(&mut self, c: &Credential) -> Result<bool> {
        match c {
            Credential::Password(p) if self.allows(MethodKind::Password) => {
                self.prompter.step(StepKind::Note, "Trying the saved password".into());
                let r = self.handle.authenticate_password(&*self.user, &**p).await?;
                Ok(self.done(r))
            }
            Credential::Key(k) if self.allows(MethodKind::PublicKey) => self.try_key(k).await,
            Credential::SystemAgent(path) if self.allows(MethodKind::PublicKey) => self.try_agent(path).await,
            _ => Ok(false),
        }
    }

    async fn rsa_hash(&mut self, a: &Algorithm) -> Option<HashAlg> {
        match a {
            // `Some(None)` means the server really only knows SHA-1.
            Algorithm::Rsa { .. } => match self.handle.best_supported_rsa_hash().await {
                Ok(Some(h)) => h,
                _ => Some(HashAlg::Sha256),
            },
            _ => None,
        }
    }

    async fn try_key(&mut self, k: &AgentKey) -> Result<bool> {
        let r = match k {
            AgentKey::Local { key, certificate } => {
                let hash = self.rsa_hash(&key.algorithm()).await;
                self.prompter.step(StepKind::Note, format!("Trying key {}", keys::fingerprint(key.public_key())));
                if let Some(c) = certificate {
                    self.prompter.step(StepKind::Note, format!("Trying certificate {}", c.key_id()));
                    let k = PrivateKeyWithHashAlg::new(key.clone(), hash);
                    let r = self.handle.authenticate_openssh_cert(&*self.user, k, (**c).clone()).await?;
                    if self.done(r) {
                        return Ok(true);
                    }
                    if self.partial || !self.allows(MethodKind::PublicKey) {
                        return Ok(false);
                    }
                }
                let k = PrivateKeyWithHashAlg::new(key.clone(), hash);
                self.handle.authenticate_publickey(&*self.user, k).await?
            }
            AgentKey::External { public, signer } => {
                self.prompter.step(StepKind::Note, format!("Trying hardware key {}", keys::fingerprint(public)));
                let mut s = SignerAdapter { signer: signer.clone() };
                match self.handle.authenticate_publickey_with(&*self.user, public.clone(), None, &mut s).await {
                    // Touch ID cancelled or the key was removed: other methods may still work.
                    Err(NetError::Key(e)) => {
                        self.prompter.step(StepKind::Note, format!("Hardware key: {e}"));
                        return Ok(false);
                    }
                    r => r?,
                }
            }
        };
        Ok(self.done(r))
    }

    #[cfg(unix)]
    async fn try_agent(&mut self, path: &std::path::Path) -> Result<bool> {
        use russh::keys::agent::{client::AgentClient, AgentIdentity};
        let ids = match AgentClient::connect_uds(path).await {
            Ok(mut agent) => agent.request_identities().await.map(|ids| (agent, ids)),
            Err(e) => Err(e),
        };
        let (mut agent, ids) = match ids {
            Ok(x) => x,
            Err(e) => {
                self.prompter.step(StepKind::Note, format!("The system SSH agent is not available: {e}"));
                return Ok(false);
            }
        };
        for id in ids {
            let hash = self.rsa_hash(&id.public_key().algorithm()).await;
            self.prompter.step(StepKind::Note, format!("Trying agent key {}", id.comment()));
            let r = match id {
                AgentIdentity::PublicKey { key, .. } => {
                    self.handle.authenticate_publickey_with(&*self.user, key, hash, &mut agent).await
                }
                AgentIdentity::Certificate { certificate, .. } => {
                    self.handle.authenticate_certificate_with(&*self.user, certificate, hash, &mut agent).await
                }
            };
            match r {
                Ok(r) => {
                    if self.done(r) {
                        return Ok(true);
                    }
                    if self.partial || !self.allows(MethodKind::PublicKey) {
                        return Ok(false);
                    }
                }
                Err(e) => self.prompter.step(StepKind::Note, format!("SSH agent: {e}")),
            }
        }
        Ok(false)
    }
    #[cfg(not(unix))]
    async fn try_agent(&mut self, _: &std::path::Path) -> Result<bool> {
        Ok(false)
    }

    async fn ask(mut self, mut saved: Option<String>) -> Result<String> {
        for attempt in 0..3 {
            self.partial = false;
            if self.allows(MethodKind::KeyboardInteractive) {
                if self.keyboard_interactive(saved.take(), attempt > 0).await? {
                    return Ok(self.user);
                }
            } else if self.allows(MethodKind::Password) {
                let p = self.prompter.password(self.user.clone(), self.host.clone(), attempt > 0).await;
                let r = self.handle.authenticate_password(&*self.user, p.ok_or(NetError::Cancelled)?).await?;
                if self.done(r) {
                    return Ok(self.user);
                }
            } else {
                break;
            }
        }
        Err(NetError::AuthFailed(self.host))
    }

    async fn keyboard_interactive(&mut self, mut saved: Option<String>, failed: bool) -> Result<bool> {
        let mut r = self.handle.authenticate_keyboard_interactive_start(&*self.user, None).await?;
        loop {
            match r {
                Kbd::Success => return Ok(true),
                Kbd::Failure { remaining_methods, partial_success } => {
                    return Ok(self.done(AuthResult::Failure { remaining_methods, partial_success }))
                }
                Kbd::InfoRequest { name, instructions, prompts } => {
                    let is_password = |p: &client::Prompt| !p.echo && p.prompt.to_lowercase().contains("password");
                    let answers = if prompts.is_empty() {
                        vec![]
                    } else if prompts.len() == 1 && is_password(&prompts[0]) && saved.is_some() {
                        // Many servers ask for the plain password this way.
                        vec![saved.take().unwrap()]
                    } else if prompts.len() == 1 && is_password(&prompts[0]) && name.is_empty() && instructions.is_empty() {
                        let p = self.prompter.password(self.user.clone(), self.host.clone(), failed).await;
                        vec![p.ok_or(NetError::Cancelled)?]
                    } else {
                        let n = prompts.len();
                        let prompts = prompts.into_iter().map(|p| KeyboardPrompt { text: p.prompt, echo: p.echo }).collect();
                        let a = self.prompter.keyboard_interactive(name, instructions, prompts).await.ok_or(NetError::Cancelled)?;
                        if a.len() != n {
                            return Err(NetError::Other("wrong number of answers".into()));
                        }
                        a
                    };
                    r = self.handle.authenticate_keyboard_interactive_respond(answers).await?;
                }
            }
        }
    }
}
