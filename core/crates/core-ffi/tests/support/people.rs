#![allow(dead_code)]

use crate::common::{self, Sshd};
use async_trait::async_trait;
use core_ffi::*;
use net_ssh::{HostKeyInfo, KeyboardPrompt, PtySize, SessionState, StepKind};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use term_core::ShellEvent;
use vault_model::*;

#[derive(Default)]
pub struct App {
    pub changes: Mutex<Vec<Kind>>,
}
#[async_trait]
impl Platform for App {
    fn data_changed(&self, kinds: Vec<Kind>) {
        self.changes.lock().unwrap().extend(kinds);
    }
    async fn sign_with_enclave(&self, _: String, _: String, _: Vec<u8>) -> Result<Vec<u8>, PlatformError> {
        Err(PlatformError::Cancelled)
    }
    async fn sign_with_security_key(&self, _: SecurityKeyRequest) -> Result<SecurityKeySignature, PlatformError> {
        Err(PlatformError::Cancelled)
    }
}

#[derive(Default)]
pub struct User {
    pub host_keys: Mutex<u32>,
    pub steps: Mutex<Vec<String>>,
    pub passphrases: Mutex<VecDeque<Secret>>,
}
impl User {
    pub fn connects(&self) -> usize {
        self.steps.lock().unwrap().iter().filter(|s| s.starts_with("Connecting")).count()
    }
}
#[async_trait]
impl ConnectionPrompts for User {
    async fn verify_host_key(&self, _: HostKeyInfo) -> bool {
        *self.host_keys.lock().unwrap() += 1;
        true
    }
    async fn username(&self, _: String) -> Option<String> {
        None
    }
    async fn password(&self, _: String, _: String, _: bool) -> Option<Secret> {
        None
    }
    async fn key_passphrase(&self, _: String, _: bool) -> Option<Secret> {
        self.passphrases.lock().unwrap().pop_front()
    }
    async fn keyboard_interactive(&self, _: String, _: String, _: Vec<KeyboardPrompt>) -> Option<Vec<String>> {
        None
    }
    fn banner(&self, _: String) {}
    fn step(&self, _: StepKind, text: String) {
        self.steps.lock().unwrap().push(text);
    }
}

#[derive(Default)]
pub struct Screen {
    pub text: Mutex<String>,
    pub states: Mutex<Vec<SessionState>>,
    pub shell: Mutex<Vec<ShellEvent>>,
    pub asking: Mutex<bool>,
}
impl TerminalEvents for Screen {
    fn output(&self, data: Vec<u8>) {
        self.text.lock().unwrap().push_str(&String::from_utf8_lossy(&data));
    }
    fn state(&self, s: SessionState) {
        self.states.lock().unwrap().push(s);
    }
    fn shell(&self, e: ShellEvent) {
        self.shell.lock().unwrap().push(e);
    }
    fn password_prompt(&self, asking: bool) {
        *self.asking.lock().unwrap() = asking;
    }
}

pub fn wait(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(15), "waiting for {what}");
        std::thread::sleep(Duration::from_millis(15));
    }
}
impl Screen {
    pub fn wait(&self, text: &str) {
        let t = Instant::now();
        while !self.text.lock().unwrap().contains(text) {
            assert!(t.elapsed() < Duration::from_secs(15), "waiting for {text:?} in {:?}, {:?}", self.text.lock().unwrap(), self.states.lock().unwrap());
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    pub fn prompts(&self) -> usize {
        self.shell.lock().unwrap().iter().filter(|e| **e == ShellEvent::PromptEnd).count()
    }
}

pub struct World {
    pub core: Arc<Core>,
    pub user: Arc<User>,
    _dir: tempfile::TempDir,
}
pub fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("db").to_str().unwrap().into(), vec![3; 32], Arc::new(App::default())).unwrap();
    World { core, user: Default::default(), _dir: dir }
}
impl World {
    pub fn add_key(&self, s: &Sshd, passphrase: Option<&str>) -> String {
        if let Some(p) = passphrase {
            common::run("ssh-keygen", &["-q", "-p", "-P", "", "-N", p, "-f", &s.path("id")]);
        }
        let key = SshKey { label: "id".into(), public_key: s.read("id.pub"), private_key: Some(s.read("id")), ..Default::default() };
        self.core.save_key(PERSONAL.into(), None, key).unwrap()
    }
    pub fn add_host(&self, s: &Sshd, key: &str) -> String {
        let settings = Settings { port: Some(s.port), username: Some(s.user.clone()), key_id: Some(key.into()), ..Default::default() };
        let host = Host { label: "box".into(), address: "127.0.0.1".into(), settings, ..Default::default() };
        self.core.save_host(PERSONAL.into(), None, host).unwrap()
    }
    pub fn open(&self, host: &str, change: impl FnOnce(&mut TerminalOptions)) -> (Arc<Terminal>, Arc<Screen>) {
        let mut o = TerminalOptions { size: PtySize::default(), command: None, directory: None, startup: None, plain: false };
        change(&mut o);
        let screen = Arc::new(Screen::default());
        (self.core.clone().open_terminal(host.into(), o, self.user.clone(), screen.clone()).unwrap(), screen)
    }
}
pub fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Runtime::new().unwrap()
}

