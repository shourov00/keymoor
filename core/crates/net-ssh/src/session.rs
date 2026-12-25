use crate::{NetError, PtyEvent, PtyInput, PtySize, PtyStream, Result};
use async_trait::async_trait;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, Notify};

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum SessionState {
    Connecting { attempt: u32 },
    Connected,
    /// Mosh only: the server cannot be reached at the moment; the session continues when it can.
    Unreachable,
    Waiting { reason: String, seconds: u32, attempt: u32 },
    Ended { code: Option<u32>, signal: Option<String> },
    /// Gave up, or the failure is one that retrying cannot fix. `reconnect_now` starts again.
    Failed { reason: String },
    Closed,
}

#[async_trait]
pub trait Opener: Send + Sync {
    async fn open(&self, size: PtySize, attempt: u32) -> Result<PtyStream>;
}

#[async_trait]
pub trait SessionEvents: Send + Sync {
    /// Waited for before more output is read, so a slow screen slows the server down.
    async fn ready(&self) {}
    fn output(&self, data: Vec<u8>);
    fn state(&self, state: SessionState);
}

enum Command {
    Input(PtyInput),
    Close,
}

pub struct TerminalSession {
    commands: mpsc::UnboundedSender<Command>,
    size: Arc<Mutex<PtySize>>,
    retry: Arc<Notify>,
    state: Arc<Mutex<SessionState>>,
}

impl TerminalSession {
    /// `max_attempts` bounds how often it tries to come back; zero turns reconnecting off.
    pub fn start(opener: Arc<dyn Opener>, events: Arc<dyn SessionEvents>, size: PtySize, max_attempts: u32) -> Self {
        let (commands, rx) = mpsc::unbounded_channel();
        let size = Arc::new(Mutex::new(size));
        let retry = Arc::new(Notify::new());
        let state = Arc::new(Mutex::new(SessionState::Connecting { attempt: 0 }));
        let run = Run { opener, events, size: size.clone(), retry: retry.clone(), state: state.clone(), rx, max_attempts };
        crate::rt::spawn(run.run());
        Self { commands, size, retry, state }
    }
    pub fn write(&self, data: Vec<u8>) {
        let _ = self.commands.send(Command::Input(PtyInput::Data(data)));
    }
    pub fn resize(&self, size: PtySize) {
        if std::mem::replace(&mut *self.size.lock(), size) != size {
            let _ = self.commands.send(Command::Input(PtyInput::Resize(size)));
        }
    }
    pub fn send_break(&self) {
        let _ = self.commands.send(Command::Input(PtyInput::Break));
    }
    pub fn close(&self) {
        let _ = self.commands.send(Command::Close);
    }
    /// Reconnects at once if the session is waiting, failed or ended.
    pub fn reconnect_now(&self) {
        self.retry.notify_waiters();
    }
    pub fn state(&self) -> SessionState {
        self.state.lock().clone()
    }
}

struct Run {
    opener: Arc<dyn Opener>,
    events: Arc<dyn SessionEvents>,
    size: Arc<Mutex<PtySize>>,
    retry: Arc<Notify>,
    state: Arc<Mutex<SessionState>>,
    rx: mpsc::UnboundedReceiver<Command>,
    max_attempts: u32,
}

impl Run {
    fn set(&self, s: SessionState) {
        *self.state.lock() = s.clone();
        self.events.state(s);
    }

    /// Runs `f` while throwing away anything typed; `None` if the user closes the session.
    async fn unless_closed<T>(rx: &mut mpsc::UnboundedReceiver<Command>, f: impl std::future::Future<Output = T>) -> Option<T> {
        tokio::pin!(f);
        loop {
            tokio::select! {
                r = &mut f => return Some(r),
                c = rx.recv() => if matches!(c, None | Some(Command::Close)) { return None },
            }
        }
    }

    async fn run(mut self) {
        let (mut attempt, mut connected_once) = (0u32, false);
        loop {
            self.set(SessionState::Connecting { attempt });
            let size = *self.size.lock();
            let opened = {
                let opener = self.opener.clone();
                Self::unless_closed(&mut self.rx, async move { opener.open(size, attempt).await }).await
            };
            let end = match opened {
                None => return self.set(SessionState::Closed),
                Some(Ok(pty)) => {
                    self.set(SessionState::Connected);
                    connected_once = true;
                    let now = *self.size.lock();
                    if now != size {
                        let _ = pty.input.send(PtyInput::Resize(now)).await;
                    }
                    let since = crate::rt::Instant::now();
                    let end = self.pump(pty).await;
                    // A connection that drops straight away again must not reset the back-off.
                    if since.elapsed() > Duration::from_secs(10) {
                        attempt = 0;
                    }
                    end
                }
                Some(Err(e)) => End::Failed(e),
            };
            let retry = self.retry.clone();
            let manual = retry.notified();
            tokio::pin!(manual);
            manual.as_mut().enable();
            let (reason, auto) = match end {
                End::Closed => return self.set(SessionState::Closed),
                End::Exit(code, signal) => {
                    self.set(SessionState::Ended { code, signal });
                    (None, false)
                }
                // Do not hammer a server that never worked: report the first failure at once.
                End::Failed(e) => (Some(e.to_string()), e.is_transient() && connected_once && attempt < self.max_attempts),
            };
            if auto {
                let seconds = [1, 2, 4, 8, 15, 30][attempt.min(5) as usize];
                attempt += 1;
                self.set(SessionState::Waiting { reason: reason.unwrap_or_default(), seconds, attempt });
                let wait = async {
                    tokio::select! {
                        _ = crate::rt::sleep(Duration::from_secs(seconds as u64)) => {}
                        _ = manual => {}
                    }
                };
                if Self::unless_closed(&mut self.rx, wait).await.is_none() {
                    return self.set(SessionState::Closed);
                }
            } else {
                if let Some(reason) = reason {
                    self.set(SessionState::Failed { reason });
                }
                if Self::unless_closed(&mut self.rx, manual).await.is_none() {
                    return self.set(SessionState::Closed);
                }
                attempt = 0;
            }
        }
    }

    async fn pump(&mut self, mut pty: PtyStream) -> End {
        let events = self.events.clone();
        let state = self.state.clone();
        let reachable = |yes: bool| {
            let s = if yes { SessionState::Connected } else { SessionState::Unreachable };
            *state.lock() = s.clone();
            events.state(s);
        };
        let input = pty.input.clone();
        let rx = &mut self.rx;
        // Typing keeps flowing even while output is waiting for the screen, and the reverse.
        let typing = async {
            loop {
                match rx.recv().await {
                    None | Some(Command::Close) => {
                        let _ = input.send(PtyInput::Close).await;
                        return;
                    }
                    Some(Command::Input(i)) => {
                        if input.send(i).await.is_err() {
                            // The other side is finishing; its last event says why.
                            std::future::pending::<()>().await;
                        }
                    }
                }
            }
        };
        let output = async {
            while let Some(e) = pty.output.recv().await {
                match e {
                    PtyEvent::Data(mut d) => {
                        while d.len() < 256 * 1024 {
                            match pty.output.try_recv() {
                                Ok(PtyEvent::Data(more)) => d.extend(more),
                                Ok(PtyEvent::Reachable(yes)) => reachable(yes),
                                Ok(end) => {
                                    events.output(d);
                                    return finish(end);
                                }
                                Err(_) => break,
                            }
                        }
                        events.output(d);
                        events.ready().await;
                    }
                    PtyEvent::Reachable(yes) => reachable(yes),
                    end => return finish(end),
                }
            }
            End::Failed(NetError::Lost("the connection closed".into()))
        };
        tokio::select! {
            _ = typing => End::Closed,
            e = output => e,
        }
    }
}

enum End {
    Closed,
    Exit(Option<u32>, Option<String>),
    Failed(NetError),
}
fn finish(e: PtyEvent) -> End {
    match e {
        PtyEvent::Exit { code, signal } => End::Exit(code, signal),
        PtyEvent::Lost(why) => End::Failed(NetError::Lost(why)),
        PtyEvent::Data(_) | PtyEvent::Reachable(_) => unreachable!("data is handled by the caller"),
    }
}
