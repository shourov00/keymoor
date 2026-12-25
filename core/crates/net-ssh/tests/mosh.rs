mod common;
use common::*;
use net_ssh::*;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;

async fn screen_until(p: &mut PtyStream, vt: &mut vt100::Parser, what: &str, f: impl Fn(&str) -> bool) {
    let r = tokio::time::timeout(Duration::from_secs(25), async {
        while !f(&vt.screen().contents()) {
            match p.output.recv().await.expect("still open") {
                PtyEvent::Data(d) => vt.process(&d),
                PtyEvent::Reachable(_) => {}
                e => panic!("{e:?}"),
            }
        }
    });
    assert!(r.await.is_ok(), "{what}: {}", vt.screen().contents());
}

#[tokio::test]
async fn shell_over_mosh() {
    let s = Sshd::start("");
    let c = connect(&s).await;
    let o = MoshOptions { command: Some("PS1='$ ' exec sh".into()), ..Default::default() };
    let mut p = open_mosh(&c, "127.0.0.1", &o).await.unwrap();
    c.disconnect().await;
    let mut vt = vt100::Parser::new(24, 80, 0);
    p.input.send(PtyInput::Data(b"echo $((6*7)) h\xc3\xa9llo\r".to_vec())).await.unwrap();
    screen_until(&mut p, &mut vt, "echo", |s| s.contains("\n42 héllo")).await;
    vt.screen_mut().set_size(30, 100);
    p.input.send(PtyInput::Resize(PtySize { cols: 100, rows: 30, ..Default::default() })).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    p.input.send(PtyInput::Data(b"clear; stty size\r".to_vec())).await.unwrap();
    screen_until(&mut p, &mut vt, "resize", |s| s.starts_with("30 100")).await;
    p.input.send(PtyInput::Data(b"exit\r".to_vec())).await.unwrap();
    let end = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match p.output.recv().await.unwrap() {
                PtyEvent::Data(_) => {}
                e => return e,
            }
        }
    });
    assert_eq!(end.await.unwrap(), PtyEvent::Exit { code: None, signal: None });
}

#[tokio::test]
async fn missing_server_is_explained() {
    let s = Sshd::start("");
    let c = connect(&s).await;
    let o = MoshOptions { server: Some("/no/mosh-server".into()), ..Default::default() };
    let e = open_mosh(&c, "127.0.0.1", &o).await.err().unwrap();
    assert!(e.to_string().contains("not installed"), "{e}");
}

/// Forwards UDP badly. `cut` drops everything; every message seen after `move_on` changes comes
/// from a new address, as when switching from Wi-Fi to mobile data.
async fn bad_network(server: u16, cut: Arc<AtomicBool>, move_on: Arc<AtomicU32>) -> u16 {
    let front = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let port = front.local_addr().unwrap().port();
    tokio::spawn(async move {
        let client = Arc::new(std::sync::Mutex::new(None));
        let mut back: Vec<Arc<UdpSocket>> = vec![];
        let mut b = [0; 2048];
        let mut n = 0u32;
        loop {
            let Ok((len, from)) = front.recv_from(&mut b).await else { continue };
            *client.lock().unwrap() = Some(from);
            while back.len() <= move_on.load(Relaxed) as usize {
                let s = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
                s.connect(("127.0.0.1", server)).await.unwrap();
                let (s2, front, client, cut) = (s.clone(), front.clone(), client.clone(), cut.clone());
                tokio::spawn(async move {
                    let mut b = [0; 2048];
                    let mut n = 0u32;
                    while let Ok(len) = s2.recv(&mut b).await {
                        n = n.wrapping_mul(1103515245).wrapping_add(12345);
                        let to = client.lock().unwrap().unwrap();
                        lossy(n >> 16, front.clone(), Some(to), b[..len].to_vec(), &cut);
                    }
                });
                back.push(s);
            }
            n = n.wrapping_mul(1664525).wrapping_add(1013904223);
            lossy(n >> 16, back.last().unwrap().clone(), None, b[..len].to_vec(), &cut);
        }
    });
    port
}
fn lossy(r: u32, s: Arc<UdpSocket>, to: Option<std::net::SocketAddr>, d: Vec<u8>, cut: &AtomicBool) {
    if cut.load(Relaxed) || r % 10 < 3 {
        return;
    }
    tokio::spawn(async move {
        for copy in 0..1 + (r % 10 == 9) as u32 {
            tokio::time::sleep(Duration::from_millis((r >> 4) as u64 % 40 + copy as u64 * 15)).await;
            let _ = match to {
                Some(a) => s.send_to(&d, a).await,
                None => s.send(&d).await,
            };
        }
    });
}

#[tokio::test]
async fn bad_and_changing_networks() {
    let s = Sshd::start("");
    let c = connect(&s).await;
    let (_, out) = c.exec("mosh-server new -s -c 256 -l LANG=C.UTF-8 -- /bin/sh -c \"PS1='$ ' exec sh\"", b"", 10_000).await.unwrap();
    let out = String::from_utf8(out).unwrap();
    let mut w = out.lines().find_map(|l| l.strip_prefix("MOSH CONNECT ")).unwrap_or_else(|| panic!("{out}")).split(' ');
    let (port, key): (u16, _) = (w.next().unwrap().parse().unwrap(), w.next().unwrap().to_owned());
    let (cut, moves) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
    let relay = bad_network(port, cut.clone(), moves.clone()).await;
    let mut p = connect_mosh(([127, 0, 0, 1], relay).into(), &key, PtySize::default()).await.unwrap();
    let mut vt = vt100::Parser::new(24, 80, 0);
    for b in b"echo abcdefghijklmnopqrstuvwxyz0123456789\r" {
        p.input.send(PtyInput::Data(vec![*b])).await.unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    screen_until(&mut p, &mut vt, "typing", |s| s.contains("\nabcdefghijklmnopqrstuvwxyz0123456789")).await;
    p.input.send(PtyInput::Data(b"clear; seq 1 3000\r".to_vec())).await.unwrap();
    let want: String = (2978..=3000).map(|n| format!("{n}\n")).collect();
    screen_until(&mut p, &mut vt, "scrolling", |s| s == format!("{want}$ ").trim_end() || s == format!("{want}$ ")).await;
    cut.store(true, Relaxed);
    p.input.send(PtyInput::Data(b"clear; echo typed in the tunnel\r".to_vec())).await.unwrap();
    let mut said = false;
    let _ = tokio::time::timeout(Duration::from_secs(12), async {
        while let Some(e) = p.output.recv().await {
            said |= e == PtyEvent::Reachable(false);
            if said {
                break;
            }
        }
    })
    .await;
    assert!(said, "should report that the server is unreachable");
    moves.fetch_add(1, Relaxed);
    cut.store(false, Relaxed);
    screen_until(&mut p, &mut vt, "after the tunnel", |s| s.starts_with("typed in the tunnel")).await;
    p.input.send(PtyInput::Close).await.unwrap();
    let listening = || {
        let all = std::fs::read_to_string("/proc/net/udp").unwrap();
        all.lines().any(|l| l.split_whitespace().nth(1).is_some_and(|a| a.ends_with(&format!(":{port:04X}"))))
    };
    eventually("mosh-server ends", || !listening()).await;
}
