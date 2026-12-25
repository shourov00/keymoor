mod common;
use common::*;
use net_ssh::*;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Shell(Route, ShellOptions);
#[async_trait::async_trait]
impl Opener for Shell {
    async fn open(&self, size: PtySize, _: u32) -> Result<PtyStream> {
        let c = SshConnection::connect(&self.0, answers()).await?;
        c.open_shell(&ShellOptions { size, ..self.1.clone() }).await
    }
}
#[derive(Default)]
struct Screen(Mutex<Vec<u8>>, Mutex<Vec<SessionState>>);
impl SessionEvents for Screen {
    fn output(&self, d: Vec<u8>) {
        self.0.lock().unwrap().extend(d);
    }
    fn state(&self, s: SessionState) {
        self.1.lock().unwrap().push(s);
    }
}
impl Screen {
    fn has(&self, t: &str) -> bool {
        String::from_utf8_lossy(&self.0.lock().unwrap()).contains(t)
    }
    fn last(&self) -> SessionState {
        self.1.lock().unwrap().last().cloned().unwrap_or(SessionState::Connecting { attempt: 0 })
    }
}
/// Ends the one tmux session a test made, by its exact name.
struct Tmux(String);
impl Drop for Tmux {
    fn drop(&mut self) {
        let _ = Command::new("tmux").args(["kill-session", "-t", &format!("={}", self.0)]).stderr(Stdio::null()).status();
    }
}

#[tokio::test]
async fn session_reconnects_into_the_same_tmux() {
    let mut s = Sshd::start("");
    let tmux = Tmux(format!("net-ssh-test-{}", s.port));
    let shell = ShellOptions { command: Some(persistent_command(&tmux.0)), ..Default::default() };
    let screen = Arc::new(Screen::default());
    let t = TerminalSession::start(Arc::new(Shell(s.route(), shell)), screen.clone(), PtySize::default(), 5);
    eventually("connected", || screen.last() == SessionState::Connected).await;
    t.write(b"MARKER=kept$((1+1)); echo ready$((1+1))\r".to_vec());
    eventually("typed", || screen.has("ready2")).await;
    s.restart();
    eventually("notices", || matches!(screen.last(), SessionState::Waiting { .. })).await;
    screen.0.lock().unwrap().clear();
    t.resize(PtySize { cols: 100, rows: 30, ..Default::default() });
    t.reconnect_now();
    eventually("back", || screen.last() == SessionState::Connected).await;
    t.write(b"echo $MARKER $(tput cols)\r".to_vec());
    eventually("same shell, new size", || screen.has("kept2 100")).await;
    t.write(b"exit\r".to_vec());
    eventually("ends", || matches!(screen.last(), SessionState::Ended { .. })).await;
    t.reconnect_now();
    eventually("restarted", || screen.last() == SessionState::Connected).await;
    t.close();
    eventually("closed", || screen.last() == SessionState::Closed).await;
}

#[tokio::test]
async fn session_reports_a_first_failure_at_once() {
    let s = Sshd::start("");
    let mut spec = s.spec_with(vec![]);
    spec.port = free_port();
    let screen = Arc::new(Screen::default());
    let _t = TerminalSession::start(Arc::new(Shell(route(spec), ShellOptions::default())), screen.clone(), PtySize::default(), 5);
    eventually("fails", || matches!(screen.last(), SessionState::Failed { .. })).await;
}

#[tokio::test]
async fn local_shell() {
    let o = LocalOptions { program: Some("/bin/sh".into()), env: vec![("PS1".into(), "$ ".into())], ..Default::default() };
    let mut p = open_local(&o).unwrap();
    p.input.send(PtyInput::Resize(PtySize { cols: 90, rows: 20, ..Default::default() })).await.unwrap();
    p.input.send(PtyInput::Data(b"stty size; echo $TERM; (trap '' HUP; sleep 8) & exit 4\r".to_vec())).await.unwrap();
    let mut out = vec![];
    // The job left behind must not keep the tab open.
    let end = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match p.output.recv().await.unwrap() {
                PtyEvent::Data(d) => out.extend(d),
                e => return e,
            }
        }
    });
    assert_eq!(end.await.unwrap(), PtyEvent::Exit { code: Some(4), signal: None });
    let out = String::from_utf8_lossy(&out);
    assert!(out.contains("20 90") && out.contains("xterm-256color"), "{out}");
}

#[tokio::test]
async fn serial_port() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (d.path().join("a"), d.path().join("b"));
    let link = |p: &std::path::Path| format!("pty,raw,echo=0,link={}", p.display());
    let _socat = Process(Command::new("socat").args([link(&a), link(&b)]).spawn().unwrap());
    eventually("ports", || a.exists() && b.exists()).await;
    let o = |p: &std::path::Path| SerialOptions {
        device: p.to_str().unwrap().into(),
        baud: 9600,
        data_bits: 8,
        parity: "none".into(),
        stop_bits: 1,
        flow_control: "none".into(),
    };
    let (mut x, mut y) = (open_serial(&o(&a)).unwrap(), open_serial(&o(&b)).unwrap());
    x.input.send(PtyInput::Data(b"to y".to_vec())).await.unwrap();
    read_until(&mut y, "to y").await;
    y.input.send(PtyInput::Data(b"to x".to_vec())).await.unwrap();
    read_until(&mut x, "to x").await;
    assert!(open_serial(&o("/dev/none".as_ref())).is_err());
}

#[tokio::test]
async fn telnet() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        s.write_all(&[255, 253, 31, 255, 253, 24, 255, 251, 1]).await.unwrap();
        s.write_all(b"login: ").await.unwrap();
        let mut got = vec![];
        while !got.ends_with(b"joe\r\0") {
            got.push(s.read_u8().await.unwrap());
        }
        s.write_all(b"\r\nwelcome\r\n").await.unwrap();
        got
    });
    let o = TelnetOptions {
        address: "127.0.0.1".into(),
        port,
        proxy: None,
        term: "xterm".into(),
        size: PtySize::default(),
        timeout: Duration::from_secs(5),
    };
    let mut p = open_telnet(&o).await.unwrap();
    read_until(&mut p, "login: ").await;
    p.input.send(PtyInput::Data(b"joe\r".to_vec())).await.unwrap();
    read_until(&mut p, "welcome").await;
    assert_eq!(p.output.recv().await, Some(PtyEvent::Exit { code: None, signal: None }));
    let got = server.await.unwrap();
    assert!(got.windows(9).any(|w| w == [255, 250, 31, 0, 80, 0, 24, 255, 240]), "{got:?}");
}
