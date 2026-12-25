#![cfg(target_os = "linux")]

#[path = "../../net-ssh/tests/common/mod.rs"]
mod common;
#[path = "support/people.rs"]
mod people;

use async_trait::async_trait;
use common::Sshd;
use core_ffi::*;
use insight::*;
use net_ssh::{HostKeyInfo, KeyboardPrompt, StepKind};
use people::*;
use std::io::Write;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Seen {
    facts: Mutex<Option<ServerFacts>>,
    samples: Mutex<Vec<Sample>>,
    lines: Mutex<Vec<LogLine>>,
    notices: Mutex<Vec<String>>,
    ended: Mutex<Option<Option<String>>>,
}
impl SampleEvents for Seen {
    fn facts(&self, f: ServerFacts) {
        *self.facts.lock().unwrap() = Some(f);
    }
    fn sample(&self, s: Sample) {
        self.samples.lock().unwrap().push(s);
    }
    fn ended(&self, problem: Option<String>) {
        *self.ended.lock().unwrap() = Some(problem);
    }
}
impl LogEvents for Seen {
    fn lines(&self, l: Vec<LogLine>) {
        self.lines.lock().unwrap().extend(l);
    }
    fn notice(&self, text: String) {
        self.notices.lock().unwrap().push(text);
    }
    fn ended(&self, problem: Option<String>) {
        *self.ended.lock().unwrap() = Some(problem);
    }
}
struct Typist(User, Mutex<Vec<&'static str>>);
#[async_trait]
impl ConnectionPrompts for Typist {
    async fn verify_host_key(&self, i: HostKeyInfo) -> bool {
        self.0.verify_host_key(i).await
    }
    async fn username(&self, _: String) -> Option<String> {
        None
    }
    async fn password(&self, _: String, _: String, failed: bool) -> Option<Secret> {
        let next = self.1.lock().unwrap().pop()?;
        assert_eq!(failed, next != "wrong");
        Some(Secret { text: next.into(), save: false })
    }
    async fn key_passphrase(&self, _: String, _: bool) -> Option<Secret> {
        None
    }
    async fn keyboard_interactive(&self, _: String, _: String, _: Vec<KeyboardPrompt>) -> Option<Vec<String>> {
        None
    }
    fn banner(&self, _: String) {}
    fn step(&self, _: StepKind, _: String) {}
}

fn processes(what: &str) -> usize {
    let all = std::process::Command::new("ps").args(["-eo", "args"]).output().unwrap();
    String::from_utf8_lossy(&all.stdout).lines().filter(|l| l.contains(what)).count()
}

#[test]
fn live_numbers_and_logs() {
    let s = Sshd::start("");
    let w = world();
    let host = w.add_host(&s, &w.add_key(&s, None));
    let i = w.core.clone().inspect(host, w.user.clone());
    let seen = Arc::new(Seen::default());
    let watch = i.clone().watch(1.0, seen.clone());
    wait("three samples", || seen.samples.lock().unwrap().len() >= 3);
    assert!(!seen.facts.lock().unwrap().clone().unwrap().host.is_empty());
    let x = seen.samples.lock().unwrap()[0].clone();
    assert!(x.memory.total > 0 && !x.volumes.is_empty() && x.processes.iter().any(|p| !p.command.is_empty()), "{x:?}");
    watch.set_interval(None);
    std::thread::sleep(std::time::Duration::from_millis(1200));
    let n = seen.samples.lock().unwrap().len();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert_eq!(seen.samples.lock().unwrap().len(), n, "paused");
    watch.set_interval(Some(2.0));
    wait("the next", || seen.samples.lock().unwrap().len() > n);
    watch.stop();
    wait("the end", || *seen.ended.lock().unwrap() == Some(None));

    let path = s.path("my app.log");
    std::fs::write(&path, "2026-01-02T03:04:05Z ERROR one\ntwo\n").unwrap();
    let source = LogSource::File { path: path.clone() };
    let seen = Arc::new(Seen::default());
    let watch = i.clone().follow_log(source.clone(), 100, seen.clone());
    let texts = || seen.lines.lock().unwrap().iter().map(|l| l.text.clone()).collect::<Vec<_>>();
    wait("what is there", || texts().len() == 2);
    assert_eq!(seen.lines.lock().unwrap()[0], LogLine { at: Some(1_767_323_045.0), level: LogLevel::Error, program: None, text: "ERROR one".into() });
    writeln!(std::fs::OpenOptions::new().append(true).open(&path).unwrap(), "three").unwrap();
    wait("what is added", || texts() == ["ERROR one", "two", "three"]);
    assert!(processes(&path) > 0);
    watch.stop();
    wait("the end", || *seen.ended.lock().unwrap() == Some(None));
    wait("nothing left on the server", || processes(&path) == 0);
    let watch = i.clone().follow_log(source.clone(), 100, seen.clone());
    wait("it to run", || processes(&path) > 0);
    drop(watch);
    wait("nothing left on the server", || processes(&path) == 0);

    let rt = rt();
    let found = rt.block_on(i.clone().search_log(source, "TWO".into(), 10)).unwrap();
    assert_eq!(found.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["two"]);
    let e = rt.block_on(i.clone().search_log(LogSource::File { path: "/nowhere".into() }, "x".into(), 10)).unwrap_err();
    assert!(e.to_string().contains("/nowhere"), "{e}");

    let log = s.path("access.log");
    std::fs::write(&log, "1.1.1.1 - - [02/Jan/2026:03:10:00 +0000] \"GET /a HTTP/1.1\" 200 100 \"-\" \"curl/8\" 0.5\n").unwrap();
    let r = rt.block_on(i.clone().web_report(LogSource::File { path: log }, None)).unwrap();
    assert_eq!((r.requests, r.pages[0].path.as_str(), r.slow), (1, "/a", Some(0.5)));
    assert_eq!(rt.block_on(i.clone().web_report(LogSource::File { path }, Some(60))).unwrap().requests, 0);
    assert!(!rt.block_on(i.clone().logs()).unwrap().places.is_empty());
    rt.block_on(i.clone().login_report(60)).unwrap();
    assert!(rt.block_on(i.clone().inventory()).unwrap().ports.iter().any(|p| p.port == s.port));

    let mut child = std::process::Command::new("sleep").arg("60").spawn().unwrap();
    rt.block_on(i.clone().end_process(child.id(), false)).unwrap();
    child.wait().unwrap();
    assert!(rt.block_on(i.end_process(child.id(), false)).is_err());
}

#[test]
fn administrator_rights() {
    // A server where the user is nobody special: `id` and `sudo` of our own come first.
    let bin = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let p = bin.path().join(name);
        std::fs::write(&p, text).unwrap();
        common::run("chmod", &["755", p.to_str().unwrap()]);
    };
    write("id", "#!/bin/sh\nif [ -n \"$ROOT\" ]; then echo 0; else echo 1000; fi\n");
    write(
        "sudo",
        "#!/bin/sh\ncase $1 in\n-n) exit 1;;\n-S) shift 3; read -r p; [ \"$p\" = \"it's right\" ] || { echo 'Sorry, try again.' >&2; exit 1; }; ROOT=1 exec \"$@\";;\nesac\n",
    );
    let s = Sshd::start(&format!("SetEnv PATH={}:/usr/bin:/bin\n", bin.path().display()));
    let w = world();
    let host = w.add_host(&s, &w.add_key(&s, None));
    let typist = Arc::new(Typist(User::default(), Mutex::new(vec!["it's right", "wrong"])));
    let i = w.core.clone().inspect(host, typist.clone());
    let rt = rt();
    assert!(!i.is_root());
    rt.block_on(i.clone().become_root()).unwrap();
    assert!(i.is_root() && typist.1.lock().unwrap().is_empty());
    // The password goes ahead of a log that is followed until its input ends.
    let path = s.path("secret.log");
    std::fs::write(&path, "one\n").unwrap();
    let seen = Arc::new(Seen::default());
    let watch = i.clone().follow_log(LogSource::File { path: path.clone() }, 10, seen.clone());
    wait("a line", || seen.lines.lock().unwrap().iter().map(|l| l.text.as_str()).eq(["one"]));
    watch.stop();
    wait("nothing left on the server", || processes(&path) == 0);
    i.give_up_root();
    assert!(matches!(rt.block_on(i.clone().become_root()), Err(CoreError::Cancelled)));
}
