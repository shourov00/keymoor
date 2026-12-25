use crate::connect::ConnectionPrompts;
use crate::insight::{problem, Inspector};
use crate::{fail, run, Core, CoreError, Result};
use ::insight::*;
use net_ssh::{ExecOutput, NetError, SshConnection};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[uniffi::export(with_foreign)]
pub trait InstallEvents: Send + Sync {
    fn sent(&self, done: u64, total: u64);
}

#[uniffi::export]
impl Inspector {
    pub async fn hub(self: Arc<Self>) -> Result<HubOnServer> {
        run(async move { Ok(hub_on_server(&self.output(&find_hub(), None).await?.text())) }).await
    }
    /// Installs the hub or replaces an older one, which keeps what it knows. `program` is packed
    /// with gzip. Needs administrator rights.
    pub async fn install_hub(self: Arc<Self>, program: Vec<u8>, events: Arc<dyn InstallEvents>) -> Result<HubAccess> {
        run(async move {
            let folder = self.send(&program, &*events).await?;
            let r = self.output(&install_hub(&folder, &hub_build(program)), self.rights()).await;
            let _ = self.output(&discard_hub(&folder), None).await;
            access(&r?.check()?.text())
        })
        .await
    }
    /// How to sign in to the hub that is there. Needs administrator rights.
    pub async fn hub_access(self: Arc<Self>) -> Result<HubAccess> {
        run(async move { access(&self.output(&find_hub_key(), self.rights()).await?.check()?.text()) }).await
    }
    /// Removes the hub with everything it knows. Needs administrator rights.
    pub async fn remove_hub(self: Arc<Self>) -> Result<()> {
        run(async move { self.output(&remove_hub(), self.rights()).await?.check().map(drop) }).await
    }
}
/// Tells one build of the hub from another, see [`HubOnServer::build`].
#[uniffi::export]
pub fn hub_build(program: Vec<u8>) -> String {
    hex::encode(&Sha256::digest(program)[..8])
}
fn access(text: &str) -> Result<HubAccess> {
    hub_access(text).map_or_else(|| fail("the server did not say how to reach the monitor"), Ok)
}
impl Inspector {
    async fn send(&self, program: &[u8], events: &dyn InstallEvents) -> Result<String> {
        let mut s = self.begin(RECEIVE_HUB, None).await?;
        let mut done = 0;
        for part in program.chunks(128 * 1024) {
            s.write(part).await?;
            done += part.len() as u64;
            events.sent(done, program.len() as u64);
        }
        s.finish_input().await;
        let (mut out, mut err) = (vec![], vec![]);
        while let Some(o) = s.next().await? {
            match o {
                ExecOutput::Out(d) => out.extend(d),
                ExecOutput::Err(d) => err.extend(d),
            }
        }
        if s.exit_code() != Some(0) {
            return problem(&String::from_utf8_lossy(&err));
        }
        Ok(String::from_utf8_lossy(&out).trim().to_owned())
    }
}

#[derive(uniffi::Record)]
pub struct HttpAnswer {
    pub status: u16,
    /// Names are in small letters.
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}
/// A port of a server that only the server itself reaches, for requests over SSH. Stays connected
/// between them, so that a server that is asked often does not see a login each time.
#[derive(uniffi::Object)]
pub struct Door {
    core: Arc<Core>,
    host: String,
    port: u16,
    connection: tokio::sync::Mutex<Option<SshConnection>>,
}
#[uniffi::export]
impl Core {
    pub fn door(self: Arc<Self>, host_id: String, port: u16) -> Arc<Door> {
        Arc::new(Door { core: self, host: host_id, port, connection: Default::default() })
    }
}
#[uniffi::export]
impl Door {
    pub async fn ask(self: Arc<Self>, method: String, path: String, headers: HashMap<String, String>, body: Vec<u8>, prompts: Arc<dyn ConnectionPrompts>) -> Result<HttpAnswer> {
        const LONGEST: Duration = Duration::from_secs(20);
        run(async move {
            let q = request(&method, &path, self.port, &headers, &body)?;
            // Connecting may take as long as the user needs to answer questions.
            let kept = self.connection.lock().await.clone().filter(|c| !c.is_closed());
            let was_kept = kept.is_some();
            let mut c = match kept {
                Some(c) => c,
                None => self.connect(prompts.clone(), false).await?,
            };
            let mut stream = match net_ssh::rt::timeout(LONGEST, c.open_port(self.port)).await {
                Ok(Ok(s)) => s,
                // Nobody listens there, or it is not allowed: a new connection changes nothing.
                Ok(Err(NetError::Refused(why))) => return Err(refused(&why)),
                // It broke while nobody used it, for example while the device slept.
                r if was_kept => {
                    drop(r);
                    c = self.connect(prompts, true).await?;
                    c.open_port(self.port).await?
                }
                Ok(Err(e)) => return Err(e.into()),
                Err(_) => return self.gone().await,
            };
            let work = async {
                stream.write_all(&q).await?;
                let mut all = vec![];
                (&mut stream).take(16 << 20).read_to_end(&mut all).await?;
                Ok::<_, std::io::Error>(all)
            };
            match net_ssh::rt::timeout(LONGEST, work).await {
                Ok(Ok(all)) => answer(&all),
                _ => self.gone().await,
            }
        })
        .await
    }
    /// Lets go of the connection. The next request makes a new one.
    pub async fn close(self: Arc<Self>) {
        let _ = run(async move {
            *self.connection.lock().await = None;
            Ok(())
        })
        .await;
    }
}
impl Door {
    async fn connect(&self, prompts: Arc<dyn ConnectionPrompts>, fresh: bool) -> Result<SshConnection> {
        let c = self.core.connection(&self.host, prompts, fresh).await?;
        *self.connection.lock().await = Some(c.clone());
        Ok(c)
    }
    async fn gone<T>(&self) -> Result<T> {
        *self.connection.lock().await = None;
        Err(CoreError::Offline("the server did not answer in time".into()))
    }
}
fn refused(why: &str) -> CoreError {
    if why.contains("not allowed") {
        return CoreError::Failed("the server's SSH settings do not let this app reach the monitor (AllowTcpForwarding)".into());
    }
    CoreError::Offline("the monitor does not run on the server".into())
}
/// Version 1.0, so that the answer comes in one piece and ends with the connection.
fn request(method: &str, path: &str, port: u16, headers: &HashMap<String, String>, body: &[u8]) -> Result<Vec<u8>> {
    let mut q = format!("{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        q += &format!("{k}: {v}\r\n");
    }
    // Method, address, and two lines of our own.
    if q.matches('\n').count() != 3 + headers.len() || path.contains([' ', '\r']) || q.replace("\r\n", "").contains('\r') {
        return fail("this request cannot be sent");
    }
    Ok([q.as_bytes(), b"\r\n", body].concat())
}
fn answer(all: &[u8]) -> Result<HttpAnswer> {
    let bad = || CoreError::Failed("this is not the monitor".into());
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(bad)?;
    let head = String::from_utf8_lossy(&all[..end]);
    let mut lines = head.split("\r\n");
    let first = lines.next().filter(|l| l.starts_with("HTTP/1.")).ok_or_else(bad)?;
    let status = first.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
    let headers: HashMap<_, _> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_owned())).collect();
    let body = all[end + 4..].to_vec();
    if headers.get("content-length").and_then(|l| l.parse().ok()).is_some_and(|l: usize| body.len() < l) {
        return Err(CoreError::Offline("the connection was lost".into()));
    }
    Ok(HttpAnswer { status, headers, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_answers() {
        let h = HashMap::from([("Cookie".to_owned(), "hub=1".to_owned())]);
        let q = String::from_utf8(request("POST", "/api/a?b=1", 8484, &h, b"{}").unwrap()).unwrap();
        assert_eq!(q, "POST /api/a?b=1 HTTP/1.0\r\nHost: 127.0.0.1:8484\r\nContent-Length: 2\r\nCookie: hub=1\r\n\r\n{}");
        assert!(request("GET", "/a\r\nX: y", 1, &h, b"").is_err());
        assert!(request("GET", "/a b", 1, &h, b"").is_err());
        assert!(request("GET", "/", 1, &HashMap::from([("A".to_owned(), "1\r\nB: 2".to_owned())]), b"").is_err());

        let a = answer(b"HTTP/1.0 200 OK\r\nSet-Cookie: hub=x; Path=/\r\ncontent-length: 4\r\n\r\na\r\n\r").unwrap();
        assert_eq!((a.status, &*a.headers["set-cookie"], &*a.body), (200, "hub=x; Path=/", &b"a\r\n\r"[..]));
        assert!(matches!(answer(b"HTTP/1.0 200 OK\r\ncontent-length: 4\r\n\r\nab"), Err(CoreError::Offline(_))));
        assert!(answer(b"SSH-2.0-OpenSSH\r\n\r\n").is_err() && answer(b"").is_err());
    }
}
