#![allow(dead_code)]

use async_trait::async_trait;
use net_ssh::*;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Process(pub Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}
pub fn wait_port(port: u16) {
    let t = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(t.elapsed() < Duration::from_secs(10), "server on {port} did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
}
pub fn run(cmd: &str, args: &[&str]) {
    let o = Command::new(cmd).args(args).output().unwrap();
    assert!(o.status.success(), "{cmd} {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

pub struct Sshd {
    _child: Process,
    pub port: u16,
    pub dir: tempfile::TempDir,
    pub user: String,
    config: PathBuf,
}

impl Sshd {
    pub fn start(extra: &str) -> Self {
        Self::start_with(extra, "ed25519")
    }
    pub fn start_with(extra: &str, host_key: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n).to_str().unwrap().to_owned();
        run("ssh-keygen", &["-q", "-t", host_key, "-N", "", "-f", &p("host")]);
        run("ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-C", "test key", "-f", &p("id")]);
        std::fs::copy(p("id.pub"), p("authorized")).unwrap();
        let port = free_port();
        let _ = std::fs::create_dir_all("/run/sshd");
        std::fs::write(
            p("config"),
            format!(
                "ListenAddress 127.0.0.1\nPort {port}\nHostKey {}\nAuthorizedKeysFile {}\nStrictModes no\nPidFile none\n\
                 PasswordAuthentication no\nUsePAM no\nSubsystem sftp internal-sftp\nAcceptEnv LANG TEST_*\n\
                 MaxStartups 100\nLogLevel ERROR\n{extra}\n",
                p("host"),
                p("authorized")
            ),
        )
        .unwrap();
        let config = dir.path().join("config");
        let child = spawn_sshd(&config);
        wait_port(port);
        Self { _child: child, port, user: whoami(), dir, config }
    }
    pub fn path(&self, n: &str) -> String {
        self.dir.path().join(n).to_str().unwrap().to_owned()
    }
    pub fn read(&self, n: &str) -> String {
        std::fs::read_to_string(self.path(n)).unwrap()
    }
    pub fn spec(&self) -> HostSpec {
        self.spec_with(vec![Credential::Key(AgentKey::from_text(&self.read("id"), None, None).unwrap())])
    }
    pub fn spec_with(&self, credentials: Vec<Credential>) -> HostSpec {
        HostSpec {
            label: "test".into(),
            address: "127.0.0.1".into(),
            port: self.port,
            username: Some(self.user.clone()),
            credentials,
            known_keys: vec![],
            options: SshOptions { connect_timeout: Duration::from_secs(5), ..Default::default() },
        }
    }
    pub fn route(&self) -> Route {
        route(self.spec())
    }
    pub fn restart(&mut self) {
        self.kill_connections();
        let _ = self._child.0.kill();
        let _ = self._child.0.wait();
        self._child = spawn_sshd(&self.config);
        wait_port(self.port);
    }
    pub fn kill_connections(&self) {
        // Only the descendants of this sshd. It uses two processes per connection unless root logs in.
        for pid in descendants(self._child.0.id()) {
            let _ = Command::new("kill").args(["-KILL", &pid.to_string()]).stderr(Stdio::null()).status();
        }
    }
}
fn descendants(pid: u32) -> Vec<u32> {
    let o = Command::new("pgrep").args(["-P", &pid.to_string()]).output().unwrap();
    let children: Vec<u32> = String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.parse().ok()).collect();
    children.into_iter().flat_map(|c| [vec![c], descendants(c)].concat()).collect()
}
fn spawn_sshd(config: &Path) -> Process {
    Process(
        Command::new("/usr/sbin/sshd").args(["-D", "-e", "-f"]).arg(config).stderr(Stdio::inherit()).spawn().unwrap(),
    )
}
pub fn whoami() -> String {
    String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap().trim().to_owned()
}
pub fn route(spec: HostSpec) -> Route {
    Route { hops: vec![spec], proxy: None, agent: None }
}

#[derive(Default)]
pub struct Answers {
    pub reject_host_key: bool,
    pub host_keys: Mutex<Vec<HostKeyInfo>>,
    pub passwords: Mutex<Vec<String>>,
    pub steps: Mutex<Vec<String>>,
    pub kbd: Mutex<Vec<Vec<String>>>,
}
#[async_trait]
impl Prompter for Answers {
    async fn verify_host_key(&self, info: HostKeyInfo) -> bool {
        self.host_keys.lock().unwrap().push(info);
        !self.reject_host_key
    }
    async fn username(&self, _: String) -> Option<String> {
        Some(whoami())
    }
    async fn password(&self, _: String, _: String, _: bool) -> Option<String> {
        self.passwords.lock().unwrap().pop()
    }
    async fn keyboard_interactive(&self, _: String, _: String, _: Vec<KeyboardPrompt>) -> Option<Vec<String>> {
        self.kbd.lock().unwrap().pop()
    }
    fn step(&self, _: StepKind, t: String) {
        self.steps.lock().unwrap().push(t);
    }
}
pub fn answers() -> Arc<Answers> {
    Arc::new(Answers::default())
}
pub async fn connect(s: &Sshd) -> SshConnection {
    SshConnection::connect(&s.route(), answers()).await.unwrap()
}

pub async fn read_until(p: &mut PtyStream, needle: &str) -> String {
    let mut all = vec![];
    let r = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(e) = p.output.recv().await {
            match e {
                PtyEvent::Data(d) => all.extend(d),
                e => panic!("ended with {e:?} after {:?}", String::from_utf8_lossy(&all)),
            }
            if String::from_utf8_lossy(&all).contains(needle) {
                return;
            }
        }
    })
    .await;
    let text = String::from_utf8_lossy(&all).into_owned();
    assert!(r.is_ok(), "no {needle:?} in {text:?}");
    text
}
pub async fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..600 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("never happened: {what}");
}
pub async fn echo_server() -> u16 {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = s.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    port
}
