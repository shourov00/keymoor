use crate::connect::{channel_refused, proxy, ConnectionPrompts, Target};
use crate::{fail, now, run, Core, Result, PERSONAL};
use async_trait::async_trait;
use net_ssh::{
    open_mosh, open_telnet, MoshOptions, persistent_command, NetError, Opener, PtySize, PtyStream, SessionEvents, SessionState,
    SftpClient, ShellOptions, SshConnection, StepKind, TelnetOptions, TerminalSession, WeakConnection,
};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;
use web_time::Instant;
use term_core::{complete, complete_paths, HistoryItem, LineTracker, PathEntry, ShellEvent, ShellTracker, SnippetItem, Suggestion};
use vault_model::{Kind, Protocol, SessionLog, Snippet};
use vault_store::{LogWriter, Role};

/// Called from background threads. `output` should return quickly, but may block to slow down a
/// flood.
#[uniffi::export(with_foreign)]
pub trait TerminalEvents: Send + Sync {
    fn output(&self, data: Vec<u8>);
    fn state(&self, state: SessionState);
    fn shell(&self, event: ShellEvent);
    fn password_prompt(&self, asking: bool);
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct TerminalOptions {
    pub size: PtySize,
    /// Run this instead of the login shell.
    pub command: Option<String>,
    pub directory: Option<String>,
    /// Typed after the host's own startup commands.
    pub startup: Option<String>,
    pub plain: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct LocalShellOptions {
    pub size: PtySize,
    /// The login shell when empty.
    pub program: Option<String>,
    pub directory: Option<String>,
}

#[derive(uniffi::Object)]
pub struct Terminal {
    core: Arc<Core>,
    /// `None` for a shell on this device.
    host: Option<Target>,
    session: Arc<TerminalSession>,
    tee: Arc<Tee>,
    connection: Arc<Mutex<Link>>,
    /// With the number of the connection it belongs to.
    sftp: tokio::sync::Mutex<Option<(u64, SftpClient)>>,
    listing: Mutex<Option<(String, Instant, Vec<PathEntry>)>>,
    history: Mutex<Option<Vec<HistoryItem>>>,
}

/// The SSH connection under a terminal, if any. It changes with each reconnect.
#[derive(Default)]
struct Link {
    number: u64,
    connection: WeakConnection,
}
impl Link {
    fn set(&mut self, connection: WeakConnection) {
        self.number += 1;
        self.connection = connection;
    }
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

struct HostOpener {
    core: Arc<Core>,
    host_id: String,
    options: TerminalOptions,
    prompts: Arc<dyn ConnectionPrompts>,
    connection: Arc<Mutex<Link>>,
}

impl HostOpener {
    fn startup(&self, t: &Target) -> Option<String> {
        let s = &t.settings;
        let mut lines = vec![];
        if !self.options.plain {
            let snippet = s.startup_snippet_id.as_ref().and_then(|i| self.core.store.find::<Snippet>(Kind::Snippet, i).ok().flatten());
            lines.extend(snippet.map(|e| vault_model::render(&e.value.script, &[])));
            lines.extend(s.startup_command.clone());
            lines.extend(s.agent_command.clone());
        }
        lines.extend(self.options.startup.clone());
        let text = lines.iter().map(|l| l.trim().replace("\r\n", "\n").replace('\n', "\r")).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\r");
        (!text.is_empty()).then_some(text)
    }

    async fn open_host(&self, size: PtySize) -> Result<PtyStream> {
        let t = self.core.target(&self.host_id)?;
        let s = &t.settings;
        let term = s.term_type.clone().filter(|t| !t.is_empty()).unwrap_or("xterm-256color".into());
        let protocol = s.protocol.unwrap_or_default();
        match protocol {
            Protocol::Ssh | Protocol::Mosh => {}
            Protocol::Telnet => {
                let address = t.host.address.trim().to_owned();
                let port = s.telnet_port.unwrap_or(23);
                self.prompts.step(StepKind::Connecting, format!("Connecting to {address}:{port} with Telnet (not encrypted)"));
                let timeout = Duration::from_secs(s.connect_timeout_secs.unwrap_or(15).into());
                let stream = open_telnet(&TelnetOptions { address, port, proxy: proxy(s), term, size, timeout }).await?;
                let _ = self.core.store.note_connection(&t.vault_id, &t.id, now());
                return Ok(stream);
            }
            #[cfg(any(target_os = "macos", target_os = "linux", windows, target_arch = "wasm32"))]
            Protocol::Serial => {
                let Some(device) = t.host.serial_device.clone() else { return fail("no serial port is chosen for this host") };
                let o = t.host.serial.clone().unwrap_or_default();
                let or = |v: &str, d: &str| if v.is_empty() { d.to_owned() } else { v.to_owned() };
                let options = net_ssh::SerialOptions {
                    device,
                    baud: if o.baud_rate == 0 { 9600 } else { o.baud_rate },
                    data_bits: if o.data_bits == 0 { 8 } else { o.data_bits },
                    stop_bits: if o.stop_bits == 0 { 1 } else { o.stop_bits },
                    parity: or(&o.parity, "none"),
                    flow_control: or(&o.flow_control, "none"),
                };
                #[cfg(target_arch = "wasm32")]
                return Ok(net_ssh::here::open_serial(&options).await?);
                #[cfg(not(target_arch = "wasm32"))]
                return Ok(net_ssh::open_serial(&options)?);
            }
            #[cfg(any(target_os = "macos", target_os = "linux", windows, target_arch = "wasm32"))]
            Protocol::Local => return local_shell(None, self.options.directory.clone(), size).await,
            #[allow(unreachable_patterns)]
            _ => return fail("this kind of connection is not available on this device"),
        }

        let conn = self.core.connection(&self.host_id, self.prompts.clone(), false).await?;
        self.connection.lock().set(conn.downgrade());
        let system = self.core.detect_system(&conn, &t).await;
        let unix = system.as_deref().is_some_and(|s| s != "windows");
        // A command before the shell needs a Unix shell to be understood.
        let folder = self.options.directory.as_deref().filter(|_| unix).map(|d| format!("cd {} 2>/dev/null; ", quote(d))).unwrap_or_default();
        let persistent = s.tmux_session.as_deref().filter(|n| !n.trim().is_empty() && unix);
        let command = match (&self.options.command, persistent) {
            (Some(c), _) => Some(format!("{folder}{c}")),
            (_, Some(name)) => Some(format!("{folder}{}", persistent_command(name))),
            _ if unix && s.shell_integration != Some(false) => Some(format!("{folder}{}", term_core::integrated_shell())),
            _ if !folder.is_empty() => Some(format!("{folder}exec \"${{SHELL:-/bin/sh}}\" -l")),
            _ => None,
        };
        let startup = self.startup(&t);
        if protocol == Protocol::Mosh {
            if s.jump_host_ids.as_ref().is_some_and(|j| !j.is_empty()) || proxy(s).is_some() {
                return fail("Mosh cannot run through jump hosts or proxies. Use SSH for this host");
            }
            let options = MoshOptions { size, server: s.mosh_command.clone(), ports: s.mosh_ports.clone(), command };
            let stream = open_mosh(&conn, t.host.address.trim(), &options).await?;
            if let Some(text) = startup {
                let _ = stream.input.send(net_ssh::PtyInput::Data(format!("{text}\r").into_bytes())).await;
            }
            return Ok(stream);
        }
        let mut env: Vec<_> = s.env.iter().flatten().map(|e| (e.name.clone(), e.value.clone())).collect();
        if !env.iter().any(|(n, _)| n == "LANG") {
            env.push(("LANG".into(), "en_US.UTF-8".into()));
        }
        env.push(("COLORTERM".into(), "truecolor".into()));
        let mut options = ShellOptions { term, size, env, command, startup };
        match conn.open_shell(&options).await {
            // Too many windows on one connection.
            Err(e) if channel_refused(&e) => {
                let conn = self.core.connection(&self.host_id, self.prompts.clone(), true).await?;
                self.connection.lock().set(conn.downgrade());
                match conn.open_shell(&options).await {
                    // Accounts that may not run commands still get their plain shell.
                    Err(e) if channel_refused(&e) && self.options.command.is_none() && options.command.is_some() => {
                        self.prompts.step(StepKind::Note, "Starting a plain shell".into());
                        options.command = None;
                        Ok(conn.open_shell(&options).await?)
                    }
                    r => Ok(r?),
                }
            }
            r => Ok(r?),
        }
    }
}
#[async_trait]
impl Opener for HostOpener {
    async fn open(&self, size: PtySize, _: u32) -> net_ssh::Result<PtyStream> {
        Ok(self.open_host(size).await?)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", windows, target_arch = "wasm32"))]
async fn local_shell(program: Option<String>, directory: Option<String>, size: PtySize) -> Result<PtyStream> {
    // The same shell setup as on servers, so completion and marks work here too.
    let program = program.filter(|p| !p.trim().is_empty());
    let args = if program.is_some() && !cfg!(windows) { vec!["-l".into()] } else { vec![] };
    let options = net_ssh::LocalOptions { program, args, start: Some(term_core::integrated_shell()), directory, env: vec![], size };
    #[cfg(target_arch = "wasm32")]
    return Ok(net_ssh::here::open_local(&options).await?);
    #[cfg(not(target_arch = "wasm32"))]
    Ok(net_ssh::open_local(&options)?)
}

struct LocalOpener(LocalShellOptions);
#[async_trait]
impl Opener for LocalOpener {
    #[cfg(any(target_os = "macos", target_os = "linux", windows, target_arch = "wasm32"))]
    async fn open(&self, size: PtySize, _: u32) -> net_ssh::Result<PtyStream> {
        Ok(local_shell(self.0.program.clone(), self.0.directory.clone(), size).await?)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows, target_arch = "wasm32")))]
    async fn open(&self, _: PtySize, _: u32) -> net_ssh::Result<PtyStream> {
        Err(NetError::Other("there is no shell on this device".into()))
    }
}

const BACKLOG: usize = 40 * 1024;

struct Tee {
    core: Arc<Core>,
    history_id: Option<String>,
    events: Arc<dyn TerminalEvents>,
    session: OnceLock<Weak<TerminalSession>>,
    encoding: Option<&'static encoding_rs::Encoding>,
    login: Option<(String, String)>,
    seen: Mutex<Seen>,
    /// Whether this and the next connections are logged.
    records: AtomicBool,
    /// The vault for the logs, and what is the same in all of them.
    log: (String, SessionLog),
    recorder: Mutex<Option<LogWriter>>,
    share: Mutex<Option<Arc<web_clients::SharedTerminal>>>,
    size: Mutex<PtySize>,
    painter: Mutex<term_core::Painter>,
    hold: tokio::sync::watch::Sender<bool>,
}
#[derive(Default)]
struct Seen {
    /// What guests who join a shared terminal see first.
    backlog: Vec<u8>,
    tracker: ShellTracker,
    line: LineTracker,
    decoder: Option<encoding_rs::Decoder>,
    /// The end of the output, for recognising prompts.
    tail: Vec<u8>,
    asking: bool,
    /// The shell reports commands itself.
    reports: bool,
    directory: Option<String>,
    /// Telnet logins still to be typed: 2 is the name, 1 the password.
    login_steps: u8,
    new_commands: Vec<String>,
}

impl Tee {
    fn send(&self, data: Vec<u8>) {
        if let Some(s) = self.session.get().and_then(Weak::upgrade) {
            s.write(data);
        }
    }
    fn note_command(&self, seen: &mut Seen, command: String) {
        // A leading space keeps a command out of the history, as in the shell.
        if command.starts_with(' ') || self.core.store.local_setting("history").ok().flatten().as_deref() == Some("off") {
            return;
        }
        if let Some(h) = &self.history_id {
            let _ = self.core.store.add_command(h, &command, now());
            seen.new_commands.push(command.trim().to_owned());
        }
    }
    fn begin_recording(&self) {
        let mut slot = self.recorder.lock();
        if slot.as_ref().is_some_and(LogWriter::has_begun) {
            return;
        }
        let (size, device_name) = (*self.size.lock(), self.core.device_name());
        let log = SessionLog { started_at: now(), device_name, columns: size.cols, rows: size.rows, ..self.log.1.clone() };
        *slot = Some(LogWriter::new(self.core.store.clone(), &self.log.0, log));
    }
    fn save_recording(&self) {
        if let Some(r) = &mut *self.recorder.lock() {
            let _ = r.save();
        }
    }
    fn finish_recording(&self) -> Option<String> {
        let r = self.recorder.lock().take()?;
        if !r.has_begun() {
            return None;
        }
        let id = r.finish(now()).ok().flatten();
        self.core.platform.data_changed(vec![Kind::SessionLog]);
        id
    }
}

/// How much of a log is lost at most when the app is killed. A browser stores the whole vault each
/// time.
const SAVE_EVERY: Duration = Duration::from_secs(if cfg!(target_arch = "wasm32") { 20 } else { 5 });

#[derive(Default)]
pub(crate) struct Recorders(Mutex<Vec<Weak<Tee>>>);
impl Recorders {
    fn add(&self, t: &Arc<Tee>) {
        let mut list = self.0.lock();
        list.retain(|t| t.strong_count() > 0);
        list.push(Arc::downgrade(t));
        let t = Arc::downgrade(t);
        crate::start(async move {
            loop {
                net_ssh::rt::sleep(SAVE_EVERY).await;
                let Some(t) = t.upgrade() else { return };
                t.save_recording();
            }
        });
    }
    pub(crate) fn finish(&self) {
        let list: Vec<_> = self.0.lock().iter().filter_map(Weak::upgrade).collect();
        for t in list {
            t.finish_recording();
        }
    }
}

impl Drop for Tee {
    fn drop(&mut self) {
        self.finish_recording();
    }
}

#[async_trait]
impl SessionEvents for Tee {
    async fn ready(&self) {
        if *self.hold.borrow() {
            let _ = self.hold.subscribe().wait_for(|hold| !hold).await;
        }
    }
    fn output(&self, mut data: Vec<u8>) {
        let mut found = vec![];
        let mut prompt = None;
        let mut answers = vec![];
        {
            let mut seen = self.seen.lock();
            let seen = &mut *seen;
            if let Some(d) = &mut seen.decoder {
                let mut text = String::with_capacity(d.max_utf8_buffer_length(data.len()).unwrap_or(data.len() * 3));
                let _ = d.decode_to_string(&data, &mut text, false);
                data = text.into_bytes();
            }
            for e in seen.tracker.feed(&data) {
                match &e {
                    ShellEvent::Directory(d) => seen.directory = Some(d.clone()),
                    ShellEvent::PromptStart => seen.reports = true,
                    ShellEvent::CommandStart(Some(c)) => self.note_command(seen, c.clone()),
                    // The terminal view answers this one.
                    ShellEvent::StatusQuery => continue,
                    _ => {}
                }
                found.push(e);
            }
            seen.line.output(&data);
            let keep = data.len().min(BACKLOG);
            let extra = (seen.backlog.len() + keep).saturating_sub(BACKLOG);
            seen.backlog.drain(..extra);
            seen.backlog.extend_from_slice(&data[data.len() - keep..]);
            if let Some(s) = &*self.share.lock() {
                s.output(&data);
            }
            let keep = data.len().min(256);
            seen.tail.extend_from_slice(&data[data.len() - keep..]);
            let extra = seen.tail.len().saturating_sub(256);
            seen.tail.drain(..extra);
            let tail = String::from_utf8_lossy(&seen.tail);
            if seen.login_steps > 0 {
                let end = tail.trim_end().to_lowercase();
                let (name, password) = self.login.clone().unwrap_or_default();
                if seen.login_steps == 2 && (end.ends_with("login:") || end.ends_with("username:") || end.ends_with("user name:")) {
                    seen.login_steps = 1;
                    answers.push(format!("{name}\r").into_bytes());
                } else if end.ends_with("password:") && !password.is_empty() {
                    seen.login_steps = 0;
                    answers.push(format!("{password}\r").into_bytes());
                }
            }
            let asking = seen.login_steps == 0 && term_core::is_password_prompt(&tail);
            if asking != seen.asking {
                seen.asking = asking;
                prompt = Some(asking);
            }
        }
        let begins = self.recorder.lock().as_mut().is_some_and(|r| r.write(&data).unwrap_or(false));
        if begins {
            self.core.platform.data_changed(vec![Kind::SessionLog]);
        }
        if let Some(h) = self.core.highlighter.read().clone() {
            if let Some(painted) = self.painter.lock().paint(&h, &data) {
                data = painted;
            }
        }
        self.events.output(data);
        answers.into_iter().for_each(|a| self.send(a));
        found.into_iter().for_each(|e| self.events.shell(e));
        prompt.into_iter().for_each(|p| self.events.password_prompt(p));
    }

    fn state(&self, state: SessionState) {
        match &state {
            SessionState::Connected => {
                let mut seen = self.seen.lock();
                seen.login_steps = if self.login.is_some() { 2 } else { 0 };
                seen.tail.clear();
                drop(seen);
                if self.records.load(Ordering::Relaxed) {
                    self.begin_recording();
                }
            }
            SessionState::Closed => {
                self.finish_recording();
                self.share.lock().take();
            }
            SessionState::Ended { .. } | SessionState::Failed { .. } => {
                self.finish_recording();
            }
            _ => self.save_recording(),
        }
        self.events.state(state);
    }
}

#[uniffi::export]
impl Core {
    /// Opens a terminal to a host. It connects in the background and reports through `events`.
    pub fn open_terminal(
        self: Arc<Self>,
        host_id: String,
        options: TerminalOptions,
        prompts: Arc<dyn ConnectionPrompts>,
        events: Arc<dyn TerminalEvents>,
    ) -> Result<Arc<Terminal>> {
        let t = self.target(&host_id)?;
        let connection = Arc::<Mutex<Link>>::default();
        let size = options.size;
        // The log of a single command would replace that of the last real session.
        let records = !options.plain && options.command.is_none();
        let opener = HostOpener { core: self.clone(), host_id, options, prompts, connection: connection.clone() };
        Ok(Terminal::start(self, Some(t), Arc::new(opener), connection, size, records, events))
    }

    /// A shell on this device. Not possible inside the App Store sandbox.
    pub fn open_local_terminal(self: Arc<Self>, options: LocalShellOptions, events: Arc<dyn TerminalEvents>) -> Arc<Terminal> {
        let size = options.size;
        Terminal::start(self, None, Arc::new(LocalOpener(options)), Default::default(), size, true, events)
    }
}

impl Terminal {
    fn start(
        core: Arc<Core>,
        host: Option<Target>,
        opener: Arc<dyn Opener>,
        connection: Arc<Mutex<Link>>,
        size: PtySize,
        records: bool,
        events: Arc<dyn TerminalEvents>,
    ) -> Arc<Self> {
        let s = host.as_ref().map(|h| h.settings.clone()).unwrap_or_default();
        let encoding = s.charset.as_deref().and_then(|c| encoding_rs::Encoding::for_label(c.trim().as_bytes())).filter(|e| *e != encoding_rs::UTF_8);
        let login = (s.protocol == Some(Protocol::Telnet)).then(|| s.telnet_username.clone().filter(|u| !u.is_empty())).flatten();
        let home = host.as_ref().map(|h| h.vault_id.as_str());
        let vault = home.filter(|v| core.store.vault(v).is_ok_and(|v| v.role != Role::Viewer)).unwrap_or(PERSONAL).to_owned();
        let log = SessionLog {
            host_id: host.as_ref().map(|h| h.id.clone()),
            title: title(host.as_ref()),
            device: core.store.device_id(),
            protocol: Some(if host.is_none() { Protocol::Local } else { s.protocol.unwrap_or_default() }),
            username: s.username.clone().filter(|u| !u.is_empty()),
            ..Default::default()
        };
        let records = records && s.record_sessions != Some(false) && core.keeps_logs(vault.clone());
        let tee = Arc::new(Tee {
            core: core.clone(),
            history_id: Some(host.as_ref().map_or("local".into(), |h| h.id.clone())),
            events,
            session: OnceLock::new(),
            encoding,
            login: login.map(|u| (u, s.telnet_password.clone().unwrap_or_default())),
            seen: Mutex::new(Seen { line: LineTracker::new(), decoder: encoding.map(|e| e.new_decoder_without_bom_handling()), ..Default::default() }),
            records: records.into(),
            log: (vault, log),
            recorder: Mutex::new(None),
            share: Mutex::new(None),
            size: Mutex::new(size),
            painter: Default::default(),
            hold: Default::default(),
        });
        let attempts = if s.auto_reconnect == Some(false) || host.is_none() { 0 } else { 30 };
        #[cfg(not(target_arch = "wasm32"))]
        let _rt = crate::runtime().enter();
        let session = Arc::new(TerminalSession::start(opener, tee.clone(), size, attempts));
        let _ = tee.session.set(Arc::downgrade(&session));
        core.recorders.add(&tee);
        Arc::new(Self { core, host, session, tee, connection, sftp: Default::default(), listing: Default::default(), history: Default::default() })
    }

    pub(crate) fn host_id(&self) -> Option<String> {
        self.host.as_ref().map(|h| h.id.clone())
    }
    pub(crate) fn ssh(&self) -> Option<SshConnection> {
        self.connection.lock().connection.upgrade()
    }
    pub(crate) fn store(&self) -> &vault_store::Store {
        &self.core.store
    }
    /// The next suggestion reads it again.
    pub(crate) fn forget_loaded_history(&self) {
        *self.history.lock() = None;
    }

    async fn sftp(&self) -> Option<SftpClient> {
        let mut slot = self.sftp.lock().await;
        let (number, conn) = {
            let link = self.connection.lock();
            (link.number, link.connection.upgrade())
        };
        if slot.as_ref().is_some_and(|(n, _)| *n != number) || conn.is_none() {
            *slot = None;
        }
        if slot.is_none() {
            let sftp = net_ssh::rt::timeout(Duration::from_secs(5), conn?.open_sftp()).await.ok()?.ok()?;
            *slot = Some((number, sftp));
        }
        slot.as_ref().map(|(_, s)| s.clone())
    }

    async fn entries(&self, folder: &str) -> Option<Vec<PathEntry>> {
        if let Some((f, at, list)) = &*self.listing.lock() {
            if f == folder && at.elapsed() < Duration::from_secs(10) {
                return Some(list.clone());
            }
        }
        let list: Vec<PathEntry> = if self.host.is_none() {
            #[cfg(target_arch = "wasm32")]
            return None;
            #[cfg(not(target_arch = "wasm32"))]
            {
            let folder = folder.to_owned();
            let read = move || Some(std::fs::read_dir(folder).ok()?.flatten().map(|e| PathEntry { name: e.file_name().to_string_lossy().into(), is_folder: e.path().is_dir() }).collect());
            tokio::task::spawn_blocking(read).await.ok()??
            }
        } else {
            let sftp = self.sftp().await?;
            match net_ssh::rt::timeout(Duration::from_secs(5), sftp.list(folder)).await {
                Ok(Ok(l)) => l.into_iter().map(|e| PathEntry { is_folder: e.kind == net_ssh::FileKind::Directory || e.links_to_directory, name: e.name }).collect(),
                Ok(Err(NetError::NotFound(_) | NetError::PermissionDenied(_))) => vec![],
                _ => {
                    *self.sftp.lock().await = None;
                    return None;
                }
            }
        };
        *self.listing.lock() = Some((folder.into(), Instant::now(), list.clone()));
        Some(list)
    }
}

#[uniffi::export]
impl Terminal {
    /// Keys, pastes and terminal answers. While a guest controls a shared terminal, typing here
    /// takes control back.
    pub fn write(&self, data: Vec<u8>) {
        let share = self.tee.share.lock().clone();
        if let Some(s) = share.filter(|_| !web_clients::is_terminal_answer(&data)) {
            s.take_control();
        }
        self.type_text(data);
    }
    pub fn resize(&self, size: PtySize) {
        *self.tee.size.lock() = size;
        if let Some(s) = &*self.tee.share.lock() {
            s.resize(size.cols, size.rows);
        }
        if let Some(r) = &mut *self.tee.recorder.lock() {
            r.resize(size.cols, size.rows);
        }
        self.session.resize(size);
    }
    /// Serial and Telnet.
    pub fn send_break(&self) {
        self.session.send_break();
    }
    pub fn state(&self) -> SessionState {
        self.session.state()
    }
    pub fn reconnect(&self) {
        self.session.reconnect_now();
    }
    pub fn close(&self) {
        self.session.close();
    }
    /// Asks the server for a sign of life after the app was in the background. A dead connection
    /// is given up at once, so the session reconnects without waiting for a timeout.
    pub async fn check(self: Arc<Self>) -> bool {
        let r = run(async move {
            let Some(c) = self.connection.lock().connection.upgrade() else { return Ok(false) };
            let ok = c.is_alive(Duration::from_secs(4)).await;
            if !ok {
                c.disconnect().await;
            }
            Ok(ok)
        });
        r.await.unwrap_or(false)
    }

    pub fn directory(&self) -> Option<String> {
        self.tee.seen.lock().directory.clone()
    }
    /// Types the host's saved password, for `sudo` and the like.
    pub fn type_password(&self) -> bool {
        let id = self.host.as_ref().map(|h| h.id.clone());
        let password = id.and_then(|h| self.core.target(&h).ok()).and_then(|t| if t.settings.protocol == Some(Protocol::Telnet) { t.settings.telnet_password } else { t.settings.password });
        match password.filter(|p| !p.is_empty()) {
            Some(p) => {
                self.session.write(format!("{p}\r").into_bytes());
                true
            }
            None => false,
        }
    }

    /// What the line being typed could become. Empty when that is not certain.
    pub async fn suggestions(self: Arc<Self>) -> Vec<Suggestion> {
        let r = run(async move {
            let (line, folder) = {
                let mut seen = self.tee.seen.lock();
                let mut history = self.history.lock();
                let h = history.get_or_insert_with(|| {
                    let id = self.tee.history_id.clone().unwrap_or_default();
                    let rows = self.core.store.command_history(&id, 2000).unwrap_or_default();
                    rows.into_iter().map(|(command, uses, last_used)| HistoryItem { command, uses, last_used }).collect()
                });
                for c in seen.new_commands.drain(..) {
                    match h.iter_mut().find(|i| i.command == c) {
                        Some(i) => (i.uses, i.last_used) = (i.uses + 1, now()),
                        None => h.push(HistoryItem { command: c, uses: 1, last_used: now() }),
                    }
                }
                (seen.line.line(), seen.directory.clone())
            };
            let Some(line) = line else { return Ok(vec![]) };
            let snippets: Vec<_> = self.core.store.list::<Snippet>(None, Kind::Snippet)?;
            let snippets: Vec<_> = snippets.into_iter().map(|s| SnippetItem { label: s.value.label, script: s.value.script }).collect();
            let home = match (&self.host, line.contains('~')) {
                (Some(_), true) => self.sftp().await.map(|s| s.home().to_owned()),
                (None, _) => std::env::var("HOME").ok(),
                _ => None,
            };
            let mut c = {
                let history = self.history.lock();
                complete(&line, history.as_deref().unwrap_or(&[]), &snippets, folder.as_deref(), home.as_deref())
            };
            if let Some(q) = &c.path {
                if let Some(entries) = self.entries(&q.folder).await {
                    // Files first: they are what the word at the cursor is about.
                    let mut paths = complete_paths(q, &entries);
                    paths.append(&mut c.suggestions);
                    c.suggestions = paths;
                }
            }
            Ok(c.suggestions)
        });
        r.await.unwrap_or_default()
    }
    /// Types a suggestion. `run` also presses Return.
    pub fn accept(&self, suggestion: Suggestion, run: bool) {
        let mut seen = self.tee.seen.lock();
        let line = seen.line.line().unwrap_or_default();
        let kept: String = line.chars().take(line.chars().count().saturating_sub(suggestion.erase as usize)).collect();
        let full = format!("{kept}{}", suggestion.insert);
        seen.line.set_line(&full);
        if run {
            if !seen.reports {
                self.tee.note_command(&mut seen, full);
            }
            seen.line = LineTracker::new();
        }
        drop(seen);
        let mut out = vec![0x7f; suggestion.erase as usize];
        out.extend(suggestion.insert.as_bytes());
        out.extend(run.then_some(b'\r'));
        self.session.write(out);
    }

    /// Logs the output into the vault the host lives in. Terminals do this by themselves, unless the
    /// host or the vault says no.
    pub fn start_recording(&self) {
        self.tee.records.store(true, Ordering::Relaxed);
        self.tee.begin_recording();
    }
    /// Returns the id of the finished log. Later connections of this terminal are not logged either.
    pub fn stop_recording(&self) -> Option<String> {
        self.tee.records.store(false, Ordering::Relaxed);
        self.tee.finish_recording()
    }
    pub fn is_recording(&self) -> bool {
        self.tee.records.load(Ordering::Relaxed)
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[uniffi::export]
impl Terminal {
    /// Uploads a picture or file to `/tmp` and returns its path there, quoted if needed, ready to be
    /// typed. For a shell on this device it is simply the path.
    pub async fn upload_for_paste(self: Arc<Self>, local_path: String) -> Result<String> {
        if self.host.is_none() {
            return Ok(quote_if_needed(local_path));
        }
        let name = std::path::Path::new(&local_path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        run(async move { self.send_for_paste(&name, &tokio::fs::read(&local_path).await?).await }).await
    }
}

fn quote_if_needed(path: String) -> String {
    if path.chars().all(|c| c.is_alphanumeric() || "/._-".contains(c)) { path } else { quote(&path) }
}
impl Terminal {
    /// Stops (or continues) handing over output, for a screen that cannot keep up. The server is
    /// held back in turn.
    pub fn hold_output(&self, hold: bool) {
        self.tee.hold.send_if_modified(|h| std::mem::replace(h, hold) != hold);
    }

    pub async fn send_for_paste(&self, name: &str, bytes: &[u8]) -> Result<String> {
        let Some(sftp) = self.sftp().await else { return fail("files can only be sent over an SSH connection") };
        let safe: String = name.chars().map(|c| if c.is_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
        let remote = format!("/tmp/{}-{safe}", &vault_store::new_id()[..8]);
        // Readable by nobody else before any content is in it.
        sftp.create_file(&remote).await?;
        sftp.set_mode(&remote, 0o600).await?;
        sftp.write_file(&remote, bytes).await?;
        sftp.set_mode(&remote, 0o600).await?;
        Ok(quote_if_needed(remote))
    }

    pub(crate) fn type_text(&self, data: Vec<u8>) {
        {
            let mut seen = self.tee.seen.lock();
            if let Some(c) = seen.line.typed(&data) {
                if !seen.reports {
                    self.tee.note_command(&mut seen, c);
                }
            }
        }
        let data = match self.tee.encoding {
            Some(e) if !data.is_ascii() => e.encode(&String::from_utf8_lossy(&data)).0.into_owned(),
            _ => data,
        };
        self.session.write(data);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn begin_share(&self, share: Arc<web_clients::SharedTerminal>) {
        // The screen so far and what follows must meet without a gap.
        let seen = self.tee.seen.lock();
        let size = *self.tee.size.lock();
        share.resize(size.cols, size.rows);
        share.output(&seen.backlog);
        *self.tee.share.lock() = Some(share);
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn end_share(&self) {
        self.tee.share.lock().take();
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn share(&self) -> Option<Arc<web_clients::SharedTerminal>> {
        self.tee.share.lock().clone()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn core(&self) -> &Core {
        &self.core
    }
    pub(crate) fn title(&self) -> String {
        title(self.host.as_ref())
    }
}
fn title(host: Option<&Target>) -> String {
    host.map_or("Local".into(), |h| if h.host.label.is_empty() { h.host.address.clone() } else { h.host.label.clone() })
}
impl Drop for Terminal {
    fn drop(&mut self) {
        self.session.close();
    }
}
