#![cfg(feature = "here")]
mod common;

use common::World;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

type Socket = WebSocketStream<TcpStream>;

async fn ask(w: &World, cookie: &str, what: &str, question: Value) -> (Value, Socket) {
    let mut s = w.socket_at(&format!("/api/here/{what}"), cookie, &w.url).await.unwrap();
    s.send(Message::text(question.to_string())).await.unwrap();
    let a = s.next().await.unwrap().unwrap();
    (serde_json::from_str(a.to_text().unwrap()).unwrap(), s)
}
/// The next message that is not about how much was read.
async fn next(s: &mut Socket) -> Message {
    let work = async {
        loop {
            match s.next().await.unwrap().unwrap() {
                Message::Text(t) if t.starts_with("read ") => {}
                m => return m,
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), work).await.expect("a message")
}
async fn until(s: &mut Socket, what: &str) -> String {
    let mut all = String::new();
    while !all.contains(what) {
        match next(s).await {
            Message::Binary(d) => {
                s.send(Message::text(format!("read {}", d.len()))).await.unwrap();
                all += &String::from_utf8_lossy(&d);
            }
            m => panic!("{m:?} after {all}"),
        }
    }
    all
}

#[tokio::test]
async fn a_hub_of_its_own_offers_nothing_here() {
    let w = World::new(|_| {}).await;
    let cookie = w.sign_in().await;
    assert_eq!(w.get("/api/here", &cookie).await.0, 404);
    for what in ["shell", "listen", "udp", "serial"] {
        assert_eq!(w.socket_at(&format!("/api/here/{what}"), &cookie, &w.url).await.unwrap_err(), 404);
    }
    let r = w.http.post(format!("{}/api/here/termius", w.url)).header("cookie", &cookie).header("origin", &w.url).send().await.unwrap();
    assert_eq!(r.status(), 404);
}

#[tokio::test]
async fn only_the_apps_own_page() {
    let w = World::new(|c| c.app = true).await;
    let cookie = w.sign_in().await;
    assert_eq!(w.get("/api/here", "").await.0, 401);
    assert_eq!(w.get("/api/here", &cookie).await.1["shell"], true);
    assert_eq!(w.socket_at("/api/here/shell", &cookie, "http://localhost:1").await.unwrap_err(), 403);
    let mut s = w.socket_at("/api/here/shell", "", &w.url).await.unwrap();
    let Message::Close(Some(why)) = s.next().await.unwrap().unwrap() else { panic!() };
    assert_eq!(u16::from(why.code), 4401);
    let post = |path: &str, origin: &str| w.http.post(format!("{}{path}", w.url)).header("cookie", &cookie).header("origin", origin).send();
    assert_eq!(post("/api/here/termius", "http://localhost:1").await.unwrap().status(), 403);
    assert_eq!(post("/api/here/cloud/localhost:1/x", &w.url).await.unwrap().status(), 403);
    assert_eq!(post("/api/here/cloud/x@api.digitalocean.com/x", &w.url).await.unwrap().status(), 403);
}

#[tokio::test]
async fn a_port_of_this_device() {
    let w = World::new(|c| c.app = true).await;
    let cookie = w.sign_in().await;
    let (a, mut l) = ask(&w, &cookie, "listen", json!({ "address": "", "port": 0 })).await;
    let port = a["port"].as_u64().unwrap() as u16;
    let (taken, _) = ask(&w, &cookie, "listen", json!({ "address": "", "port": port })).await;
    assert!(taken["error"].as_str().unwrap().contains("already in use"), "{taken}");

    let mut visitor = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let told: Value = serde_json::from_str(next(&mut l).await.to_text().unwrap()).unwrap();
    assert_eq!(told["address"], "127.0.0.1");
    let (a, mut s) = ask(&w, &cookie, "accepted", json!({ "id": told["id"] })).await;
    assert_eq!(a, json!({}));
    assert!(ask(&w, &cookie, "accepted", json!({ "id": told["id"] })).await.0["error"].is_string());
    visitor.write_all(b"question").await.unwrap();
    visitor.shutdown().await.unwrap();
    assert_eq!(&next(&mut s).await.into_data()[..], b"question");
    assert_eq!(next(&mut s).await.to_text().unwrap(), "end");
    s.send(Message::binary(b"answer".to_vec())).await.unwrap();
    s.send(Message::text("end")).await.unwrap();
    let mut all = String::new();
    visitor.read_to_string(&mut all).await.unwrap();
    assert_eq!(all, "answer");

    // Letting go frees the port.
    drop(l);
    assert_eq!(ask(&w, &cookie, "listen", json!({ "address": "", "port": port })).await.0["port"], port);
}

#[tokio::test]
async fn datagrams() {
    let w = World::new(|c| c.app = true).await;
    let cookie = w.sign_in().await;
    let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    let (_, mut s) = ask(&w, &cookie, "udp", json!({ "host": "127.0.0.1", "port": port })).await;
    for m in [&b"one"[..], b"two"] {
        s.send(Message::binary(m.to_vec())).await.unwrap();
        let mut b = [0; 10];
        let (n, from) = server.recv_from(&mut b).await.unwrap();
        assert_eq!(&b[..n], m);
        server.send_to(&b[..n], from).await.unwrap();
        assert_eq!(&next(&mut s).await.into_data()[..], m);
    }
    assert!(ask(&w, &cookie, "udp", json!({ "host": "no-such-name.invalid", "port": 1 })).await.0["error"].is_string());
}

#[cfg(unix)]
#[tokio::test]
async fn a_shell_on_this_device() {
    let w = World::new(|c| c.app = true).await;
    let cookie = w.sign_in().await;
    let o = json!({ "program": "/bin/sh", "env": [["PS1", "$ "]], "size": { "cols": 90, "rows": 30, "pixel_width": 0, "pixel_height": 0 } });
    let (a, mut s) = ask(&w, &cookie, "shell", o.clone()).await;
    assert_eq!(a, json!({}));
    s.send(Message::binary(b"stty size; echo $((6*7))\r".to_vec())).await.unwrap();
    let all = until(&mut s, "\n42").await;
    assert!(all.contains("30 90"), "{all}");
    s.send(Message::text(json!({ "size": { "cols": 100, "rows": 40, "pixel_width": 0, "pixel_height": 0 } }).to_string())).await.unwrap();
    s.send(Message::binary(b"sleep 0.2; stty size\r".to_vec())).await.unwrap();
    until(&mut s, "40 100").await;
    s.send(Message::binary(b"exit 3\r".to_vec())).await.unwrap();
    let end = loop {
        if let Message::Text(t) = next(&mut s).await {
            break t;
        }
    };
    assert_eq!(serde_json::from_str::<Value>(&end).unwrap(), json!({ "code": 3 }));

    // A flood waits for the page instead of filling the memory, and closing the window ends the program.
    let (_, mut s) = ask(&w, &cookie, "shell", o).await;
    s.send(Message::binary(b"echo pid=$$=; yes\r".to_vec())).await.unwrap();
    let (mut got, mut text) = (0, String::new());
    while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_millis(500), s.next()).await {
        if let Message::Binary(d) = m {
            got += d.len();
            if text.len() < 5000 {
                text += &String::from_utf8_lossy(&d);
            }
        }
    }
    assert!(got <= 1 << 20, "{got}");
    let pid = text.split("pid=").filter_map(|t| t.split_once('=')?.0.parse::<u32>().ok()).next().expect("its number");
    drop(s);
    let gone = |pid: u32| !std::process::Command::new("kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().unwrap().success();
    for _ in 0..50 {
        if gone(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the shell still runs");
}
