mod common;
use common::*;
use net_ssh::*;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

struct Fresh(Route);
#[async_trait::async_trait]
impl Connector for Fresh {
    async fn connect(&self) -> Result<SshConnection> {
        SshConnection::connect(&self.0, answers()).await
    }
}
async fn active(t: &Tunnel) -> u16 {
    let mut w = t.watch();
    let s = tokio::time::timeout(Duration::from_secs(15), w.wait_for(|s| matches!(s, ForwardState::Active { .. } | ForwardState::Stopped { .. })));
    let s = s.await.unwrap().unwrap().clone();
    match s {
        ForwardState::Active { port } => port,
        s => panic!("{s:?}"),
    }
}
async fn echo(port: u16, data: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await?;
    let (mut r, mut w) = s.split();
    let mut out = vec![];
    let send = async {
        w.write_all(data).await?;
        w.shutdown().await
    };
    tokio::try_join!(send, r.read_to_end(&mut out))?;
    Ok(out)
}
fn rule(kind: ForwardKind, bind_port: u16) -> ForwardRule {
    ForwardRule { kind, bind_address: String::new(), bind_port }
}

#[tokio::test]
async fn local_forward_survives_a_restart() {
    let mut s = Sshd::start("");
    let dest = echo_server().await;
    let t = Tunnel::start(rule(ForwardKind::Local { host: "127.0.0.1".into(), port: dest }, 0), Arc::new(Fresh(s.route())));
    let port = active(&t).await;
    let data: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7) as u8).collect();
    let (a, b) = tokio::join!(echo(port, &data), echo(port, b"small"));
    assert!(a.unwrap() == data && b.unwrap() == b"small");
    eventually("counted as closed", || t.stats().open == 0).await;
    let st = t.stats();
    assert_eq!((st.total, st.sent, st.received), (2, 3_000_005, 3_000_005));

    // What happens when an iPad app returns from the background.
    t.check();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(active(&t).await, port);
    assert_eq!(echo(port, b"after check").await.unwrap(), b"after check");

    s.restart();
    let mut w = t.watch();
    tokio::time::timeout(Duration::from_secs(10), w.wait_for(|s| !matches!(s, ForwardState::Active { .. }))).await.unwrap().unwrap();
    assert_eq!(active(&t).await, port, "keeps its port");
    assert_eq!(echo(port, b"again").await.unwrap(), b"again");
    t.stop();
    eventually("port closed", || std::net::TcpStream::connect(("127.0.0.1", port)).is_err()).await;
}

#[tokio::test]
async fn explains_failures() {
    let s = Sshd::start("AllowTcpForwarding local");
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let kind = ForwardKind::Local { host: "127.0.0.1".into(), port: free_port() };
    let t = Tunnel::start(rule(kind.clone(), taken.local_addr().unwrap().port()), Arc::new(Fresh(s.route())));
    eventually("stops", || matches!(t.state(), ForwardState::Stopped { reason: Some(r) } if r.contains("in use"))).await;

    let t = Tunnel::start(rule(kind, 0), Arc::new(Fresh(s.route())));
    let port = active(&t).await;
    let _ = echo(port, b"x").await;
    eventually("error is shown", || t.last_error().is_some_and(|e| e.contains("could not reach"))).await;

    let t = Tunnel::start(rule(ForwardKind::Remote { host: "127.0.0.1".into(), port: 1 }, free_port()), Arc::new(Fresh(s.route())));
    eventually("remote refused", || matches!(t.state(), ForwardState::Stopped { reason: Some(r) } if r.contains("does not allow"))).await;
}

#[tokio::test]
async fn remote_forward() {
    let s = Sshd::start("");
    let dest = echo_server().await;
    for fixed in [0, free_port()] {
        let t = Tunnel::start(rule(ForwardKind::Remote { host: "127.0.0.1".into(), port: dest }, fixed), Arc::new(Fresh(s.route())));
        let port = active(&t).await;
        assert!(port != 0 && (fixed == 0 || fixed == port));
        let data = vec![9; 500_000];
        assert!(echo(port, &data).await.unwrap() == data);
        t.stop();
        eventually("server stops listening", || std::net::TcpStream::connect(("127.0.0.1", port)).is_err()).await;
    }
}

#[tokio::test]
async fn socks_proxy_and_through_it() {
    let s = Sshd::start("");
    let t = Tunnel::start(rule(ForwardKind::Dynamic, 0), Arc::new(Fresh(s.route())));
    let port = active(&t).await;
    let web = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://localhost:{}/", web.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = web.accept().await {
            let mut b = [0; 1000];
            let _ = s.read(&mut b).await;
            let _ = s.write_all(b"HTTP/1.0 200 OK\r\n\r\nhello").await;
        }
    });
    for scheme in ["socks5h", "socks5", "socks4", "socks4a"] {
        let (url, proxy) = (url.clone(), format!("{scheme}://127.0.0.1:{port}"));
        let o = tokio::task::spawn_blocking(move || {
            Command::new("curl").env_clear().args(["-s", "-4", "--noproxy", "", "-m", "5", "-x", &proxy, &url]).output().unwrap()
        });
        assert_eq!(o.await.unwrap().stdout, b"hello", "{scheme}");
    }
    let b = Sshd::start("");
    let mut r = b.route();
    r.proxy = Some(ProxySpec { kind: ProxyKind::Socks5, host: "127.0.0.1".into(), port, username: None, password: None });
    SshConnection::connect(&r, answers()).await.unwrap();
    r.hops[0].port = free_port();
    let e = SshConnection::connect(&r, answers()).await.err().unwrap();
    assert!(matches!(e, NetError::Proxy(_)), "{e:?}");
}
