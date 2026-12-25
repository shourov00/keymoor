#![cfg(target_os = "linux")]

use insight::*;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn shells() -> Vec<(Vec<String>, String)> {
    let path = std::env::var("PATH").unwrap();
    let mut all = vec![(vec!["/bin/sh".to_owned()], path.clone())];
    let busybox = path.split(':').map(|p| format!("{p}/busybox")).find(|p| Path::new(p).exists());
    match busybox {
        Some(b) => {
            let dir = std::env::temp_dir().join(format!("busybox-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            for tool in String::from_utf8(Command::new(&b).arg("--list").output().unwrap().stdout).unwrap().lines() {
                let _ = std::os::unix::fs::symlink(&b, dir.join(tool));
            }
            all.push((vec![dir.join("sh").display().to_string()], dir.display().to_string()));
        }
        None => eprintln!("no busybox: only testing /bin/sh"),
    }
    all
}
fn start((shell, path): &(Vec<String>, String), script: &str) -> std::process::Child {
    Command::new(&shell[0]).args(["-c", script]).env("PATH", path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap()
}
fn output(shell: &(Vec<String>, String), script: &str) -> Vec<u8> {
    let out = start(shell, script).wait_with_output().unwrap();
    out.stdout
}

#[test]
fn samples_this_machine() {
    for shell in shells() {
        let mut child = start(&shell, SAMPLER);
        let (mut input, mut out) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let mut m = Sampler::new();
        let (mut facts, mut sample) = (None, None);
        let mut buffer = [0; 4096];
        while sample.is_none() {
            let n = out.read(&mut buffer).unwrap();
            assert!(n > 0, "ended early");
            for r in m.feed(&buffer[..n]) {
                match r {
                    Reading::Facts(f) => {
                        facts = Some(f);
                        input.write_all(m.request().as_bytes()).unwrap();
                        std::thread::sleep(Duration::from_millis(300));
                        input.write_all(m.request().as_bytes()).unwrap();
                    }
                    Reading::Ask(a) => input.write_all(a.as_bytes()).unwrap(),
                    Reading::Sample(s) => sample = Some(s),
                    Reading::Unsupported(u) => panic!("{u}"),
                }
            }
        }
        let (f, s) = (facts.unwrap(), sample.unwrap());
        assert!(!f.host.is_empty() && !f.kernel.is_empty() && !f.user.is_empty(), "{f:?}");
        assert!(s.memory.total > 0 && s.memory.used > 0 && s.memory.used < s.memory.total, "{:?}", s.memory);
        assert!(!s.cores.is_empty() && s.load.len() == 3 && (0.0..=100.0).contains(&s.cpu.used));
        assert!(s.volumes.iter().any(|v| v.mount == "/" && v.total > 0), "{:?}", s.volumes);
        assert!(s.process_count > 1);
        let me = s.processes.iter().find(|p| p.pid == std::process::id()).expect("this test uses memory");
        assert!(me.command.contains("shells") && !me.user.is_empty() && me.memory > 1 << 20 && me.age < 600.0, "{me:?}");
        drop(input);
        assert!(child.wait().unwrap().success());
    }
}

#[test]
fn reads_files_and_their_older_parts() {
    let dir = std::env::temp_dir().join(format!("logs '{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("access.log");
    let source = LogSource::File { path: file.display().to_string() };
    std::fs::write(dir.join("access.log.1"), "one Ä\n").unwrap();
    std::fs::write(dir.join("access.log.10"), "too old\n").unwrap();
    std::fs::write(dir.join("access.log.2"), "zero\n").unwrap();
    std::fs::write(&file, "two it's\nthree\n").unwrap();
    assert!(Command::new("gzip").arg(dir.join("access.log.2")).status().unwrap().success());
    for (name, age) in [("access.log.10", "3 days ago"), ("access.log.2.gz", "3 hours ago"), ("access.log.1", "2 hours ago")] {
        assert!(Command::new("touch").args(["-d", age]).arg(dir.join(name)).status().unwrap().success());
    }
    for shell in shells() {
        std::fs::write(&file, "two it's\nthree\n").unwrap();
        let mut text = vec![];
        let mut u = Unpacked::new(|l: &str| text.push(l.to_owned()));
        u.feed(&output(&shell, &read_log(&source, Some(1440)))).unwrap();
        u.finish();
        assert_eq!(text, ["zero", "one Ä", "two it's", "three"]);
        assert_eq!(String::from_utf8_lossy(&output(&shell, &search_log(&source, "IT'S", 5))), "two it's\n");
        assert_eq!(String::from_utf8_lossy(&output(&shell, &search_log(&source, "O", 2))), "one Ä\ntwo it's\n");

        // Following: new lines come, and nothing is left behind afterwards.
        let mut child = start(&shell, &follow_log(&source, 1));
        let mut out = child.stdout.take().unwrap();
        let mut got = String::new();
        let mut until = |what: &str| {
            let mut b = [0; 100];
            while !got.contains(what) {
                let n = out.read(&mut b).unwrap();
                assert!(n > 0, "ended early: {got}");
                got += &String::from_utf8_lossy(&b[..n]);
            }
        };
        until("three\n");
        writeln!(std::fs::OpenOptions::new().append(true).open(&file).unwrap(), "four").unwrap();
        until("four\n");
        assert_eq!(got, "three\nfour\n");
        drop(child.stdin.take());
        let end = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < end, "still running");
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut rest = vec![];
        out.read_to_end(&mut rest).unwrap();

        let missing = LogSource::File { path: "/nowhere/x.log".into() };
        assert!(output(&shell, &read_log(&missing, None)).len() < 40);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn lists_what_is_there() {
    for shell in shells() {
        let p = log_places(&String::from_utf8_lossy(&output(&shell, FIND_LOGS)));
        assert!(p.places.iter().any(|p| matches!(&p.source, LogSource::File { path } if path.starts_with("/var/log/")) && p.size > Some(0) && p.modified > Some(1e9)), "{p:?}");
        let i = inventory(&String::from_utf8_lossy(&output(&shell, TAKE_INVENTORY)));
        assert!(i.ports.iter().all(|p| p.port > 0));
        output(&shell, &read_logins(60));
    }
}
