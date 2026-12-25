use crate::{NetError, Result, SshConnection};
use russh::ChannelMsg;
use tokio::sync::mpsc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PtySize {
    pub cols: u16,
    pub rows: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
}
impl Default for PtySize {
    fn default() -> Self {
        Self { cols: 80, rows: 24, pixel_width: 0, pixel_height: 0 }
    }
}

#[derive(Debug)]
pub enum PtyInput {
    Data(Vec<u8>),
    Resize(PtySize),
    /// Serial and Telnet only.
    Break,
    Close,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PtyEvent {
    Data(Vec<u8>),
    Exit { code: Option<u32>, signal: Option<String> },
    Lost(String),
    /// Mosh only: the server went quiet, or can be heard again. The session goes on either way.
    Reachable(bool),
}

pub struct PtyStream {
    pub input: mpsc::Sender<PtyInput>,
    /// Ends after `Exit` or `Lost`.
    pub output: mpsc::Receiver<PtyEvent>,
}

pub(crate) type PtyEnds = (mpsc::Receiver<PtyInput>, mpsc::Sender<PtyEvent>);
/// Both ends of a [`PtyStream`]. Output is bounded: a flood waits for the screen to keep up.
pub(crate) fn pty_pair() -> (PtyStream, PtyEnds) {
    let (input, irx) = mpsc::channel(256);
    let (otx, output) = mpsc::channel(64);
    (PtyStream { input, output }, (irx, otx))
}

/// A shell on this device.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LocalOptions {
    /// The user's own shell when empty.
    pub program: Option<String>,
    pub args: Vec<String>,
    /// What `/bin/sh` runs to start the user's shell, where there is one.
    pub start: Option<String>,
    pub directory: Option<String>,
    pub env: Vec<(String, String)>,
    pub size: PtySize,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SerialOptions {
    pub device: String,
    pub baud: u32,
    /// 5 to 8.
    pub data_bits: u8,
    /// `none`, `even` or `odd`.
    pub parity: String,
    /// 1 or 2.
    pub stop_bits: u8,
    /// `none`, `software` or `hardware`.
    pub flow_control: String,
}

#[derive(Clone, Debug)]
pub struct ShellOptions {
    pub term: String,
    pub size: PtySize,
    pub env: Vec<(String, String)>,
    pub command: Option<String>,
    pub startup: Option<String>,
}
impl Default for ShellOptions {
    fn default() -> Self {
        Self { term: "xterm-256color".into(), size: PtySize::default(), env: vec![], command: None, startup: None }
    }
}

/// A command that joins a named tmux session, creating it if needed, so work survives a lost
/// connection. Falls back to the login shell where tmux is not installed.
pub fn persistent_command(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    format!("if command -v tmux >/dev/null 2>&1; then exec tmux -u new-session -A -s '{name}'; else exec \"${{SHELL:-/bin/sh}}\" -l; fi")
}

pub(crate) async fn open_shell(conn: &SshConnection, o: &ShellOptions) -> Result<PtyStream> {
    let ch = conn.handle().channel_open_session().await?;
    if conn.has_agent() {
        ch.agent_forward(false).await?;
    }
    let z = o.size;
    ch.request_pty(
        true,
        &o.term,
        z.cols as u32,
        z.rows as u32,
        z.pixel_width as u32,
        z.pixel_height as u32,
        &[(russh::Pty::IUTF8, 1)],
    )
    .await?;
    for (k, v) in &o.env {
        // Most servers accept only a few names; a refusal is normal and not reported.
        ch.set_env(false, k, v).await?;
    }
    match &o.command {
        Some(c) => ch.exec(true, c.as_str()).await?,
        None => ch.request_shell(true).await?,
    }
    // The pty request and the shell request are answered in order.
    let (mut reader, writer) = ch.split();
    let mut early = vec![];
    for what in ["a terminal", "a shell"] {
        loop {
            match reader.wait().await {
                Some(ChannelMsg::Success) => break,
                Some(ChannelMsg::Failure) => return Err(NetError::Refused(format!("the server did not open {what}"))),
                Some(ChannelMsg::Data { data }) => early.push(data.to_vec()),
                Some(_) => {}
                None if conn.is_closed() => return Err(NetError::Lost(conn.closed().await)),
                None => return Err(NetError::Refused(format!("the server closed the session before opening {what}"))),
            }
        }
    }
    if let Some(s) = o.startup.as_deref().filter(|s| !s.is_empty()) {
        writer.data_bytes(format!("{}\r", s.trim_end_matches(['\r', '\n'])).into_bytes()).await?;
    }

    let (stream, (mut input, output)) = pty_pair();
    // Two tasks: writing waits for the server's window, which only opens again if reading goes on.
    let out = output.clone();
    let writer_task = crate::rt::spawn(async move {
        while let Some(m) = input.recv().await {
            let r = match m {
                PtyInput::Data(d) => writer.data_bytes(d).await,
                PtyInput::Resize(z) => {
                    writer.window_change(z.cols as u32, z.rows as u32, z.pixel_width as u32, z.pixel_height as u32).await
                }
                PtyInput::Break => Ok(()),
                PtyInput::Close => break,
            };
            if r.is_err() {
                return;
            }
        }
        let _ = writer.close().await;
        drop(out);
    });
    let conn = conn.clone();
    crate::rt::spawn(async move {
        for d in early {
            let _ = output.send(PtyEvent::Data(d)).await;
        }
        let mut exit = None;
        while let Some(m) = reader.wait().await {
            let data = match m {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => data,
                ChannelMsg::ExitStatus { exit_status } => {
                    exit = Some(PtyEvent::Exit { code: Some(exit_status), signal: None });
                    continue;
                }
                ChannelMsg::ExitSignal { signal_name, .. } => {
                    exit = Some(PtyEvent::Exit { code: None, signal: Some(format!("{signal_name:?}")) });
                    continue;
                }
                ChannelMsg::Close => break,
                _ => continue,
            };
            if output.send(PtyEvent::Data(data.to_vec())).await.is_err() {
                break;
            }
        }
        let end = match exit {
            Some(e) => e,
            // The channel can end a moment before the connection is known to be gone.
            None => match crate::rt::timeout(std::time::Duration::from_millis(300), conn.closed()).await {
                Ok(why) => PtyEvent::Lost(why),
                Err(_) => PtyEvent::Exit { code: None, signal: None },
            },
        };
        let _ = output.send(end).await;
        writer_task.abort();
    });
    Ok(stream)
}
