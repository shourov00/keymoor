use super::push::{self, Subscription};
use super::Hub;
use crate::store::now;
use crate::{Error, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Way {
    Push(Subscription),
    Email {
        host: String,
        port: u16,
        /// `tls`, `starttls` or `none`
        security: String,
        #[serde(default)]
        user: String,
        #[serde(default)]
        password: String,
        from: String,
        /// Several are separated by commas.
        to: String,
    },
    Telegram {
        token: String,
        chat: String,
    },
    Slack {
        url: String,
    },
    Discord {
        url: String,
    },
    /// ntfy.sh or an own server; the address ends in the topic.
    Ntfy {
        url: String,
        #[serde(default)]
        token: String,
    },
    Webhook {
        url: String,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Channel {
    pub name: String,
    #[serde(default = "yes")]
    pub on: bool,
    #[serde(flatten)]
    pub way: Way,
}
fn yes() -> bool {
    true
}

/// Stands for a secret that was entered before; it is never shown again.
const HIDDEN: &str = "••••••••";
fn secrets(kind: &str) -> &'static [&'static str] {
    match kind {
        "email" => &["password"],
        "telegram" | "ntfy" => &["token"],
        "slack" | "discord" => &["url"],
        "push" => &["endpoint", "p256dh", "auth"],
        _ => &[],
    }
}
fn hide(mut c: Value) -> Value {
    if let Some(e) = c["endpoint"].as_str() {
        // Lets a browser recognize itself.
        c["device"] = hex::encode(&Sha256::digest(e)[..8]).into();
    }
    for f in secrets(c["kind"].as_str().unwrap_or_default()) {
        if c[f].as_str().is_some_and(|v| !v.is_empty()) {
            c[f] = HIDDEN.into();
        }
    }
    c
}
fn check(c: &Channel, near: bool) -> Result<()> {
    let web = |u: &str| {
        let ok = reqwest::Url::parse(u).is_ok_and(|u| u.scheme() == "https" || (u.scheme() == "http" && (near || !matches!(c.way, Way::Push(_)))));
        if ok { Ok(()) } else { Err(Error::Invalid("this is not a web address".into())) }
    };
    if c.name.trim().is_empty() {
        return Err(Error::Invalid("a name is missing".into()));
    }
    match &c.way {
        Way::Push(s) => {
            web(&s.endpoint)?;
            push::encrypt(s, b"").map(|_| ()).ok_or(Error::Invalid("this browser's keys are not valid".into()))
        }
        Way::Slack { url } | Way::Discord { url } | Way::Ntfy { url, .. } | Way::Webhook { url } => web(url),
        Way::Email { host, from, to, .. } => {
            let ok = |a: &str| a.trim().parse::<lettre::message::Mailbox>().is_ok();
            if host.trim().is_empty() || !ok(from) || !to.split(',').all(ok) {
                return Err(Error::Invalid("the server, the sender or the receiver is not valid".into()));
            }
            Ok(())
        }
        Way::Telegram { token, chat } if token.trim().is_empty() || chat.trim().is_empty() => Err(Error::Invalid("the bot's token or the chat is missing".into())),
        Way::Telegram { .. } => Ok(()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Down,
    Warning,
    Fine,
    Test,
}
#[derive(Clone, Debug, Serialize)]
pub struct Message {
    pub monitor: Option<i64>,
    pub tone: Tone,
    pub title: String,
    pub text: String,
    pub at: i64,
}

impl Hub {
    pub fn channels(&self) -> Result<Value> {
        let db = self.db.lock();
        let mut q = db.prepare("SELECT id, config, problem FROM channels ORDER BY id")?;
        let all = q.query_map([], |r| {
            let mut c = hide(serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default());
            c["id"] = r.get::<_, i64>(0)?.into();
            c["problem"] = r.get::<_, Option<String>>(2)?.into();
            Ok(c)
        })?;
        Ok(all.collect::<rusqlite::Result<Vec<_>>>()?.into())
    }
    fn channel(&self, id: i64) -> Result<Value> {
        let text: Option<String> = self.db.lock().query_row("SELECT config FROM channels WHERE id = ?", [id], |r| r.get(0)).optional()?;
        text.and_then(|t| serde_json::from_str(&t).ok()).ok_or(Error::NotFound)
    }
    pub fn save_channel(&self, id: Option<i64>, mut c: Value) -> Result<i64> {
        if let Some(id) = id {
            let old = self.channel(id)?;
            for f in secrets(old["kind"].as_str().unwrap_or_default()) {
                if c[f] == HIDDEN {
                    c[f] = old[f].clone();
                }
            }
        }
        let c: Channel = serde_json::from_value(c).map_err(|e| Error::Invalid(e.to_string()))?;
        check(&c, self.local.ip().is_loopback())?;
        let text = serde_json::to_string(&c).map_err(|e| Error::Internal(e.to_string()))?;
        let db = self.db.lock();
        Ok(match id {
            Some(id) => {
                db.execute("UPDATE channels SET config = ?, problem = NULL WHERE id = ?", params![text, id])?;
                id
            }
            None => {
                if let Way::Push(s) = &c.way {
                    // The same browser again, perhaps with new keys.
                    let same = "UPDATE channels SET config = ?, problem = NULL WHERE config ->> 'endpoint' = ? RETURNING id";
                    if let Some(id) = db.query_row(same, params![text, s.endpoint], |r| r.get(0)).optional()? {
                        return Ok(id);
                    }
                }
                db.execute("INSERT INTO channels (config) VALUES (?)", [text])?;
                db.last_insert_rowid()
            }
        })
    }
    pub fn remove_channel(&self, id: i64) -> Result<()> {
        self.db.lock().execute("DELETE FROM channels WHERE id = ?", [id])?;
        Ok(())
    }
    pub async fn try_channel(&self, id: i64) -> Result<()> {
        let c: Channel = serde_json::from_value(self.channel(id)?).map_err(|e| Error::Internal(e.to_string()))?;
        let m = Message { monitor: None, tone: Tone::Test, title: "It works".into(), text: "Messages about your servers will arrive here.".into(), at: now() };
        let done = self.send(&c.way, &m).await;
        self.note_channel(id, &done)?;
        done.map_err(|e| Error::Invalid(e.0))
    }
    fn note_channel(&self, id: i64, done: &Result<(), Undelivered>) -> Result<()> {
        let db = self.db.lock();
        match done {
            Err(Undelivered(_, true)) => db.execute("DELETE FROM channels WHERE id = ?", [id])?,
            Err(Undelivered(why, _)) => db.execute("UPDATE channels SET problem = ? WHERE id = ?", params![why, id])?,
            Ok(()) => db.execute("UPDATE channels SET problem = NULL WHERE id = ?", [id])?,
        };
        Ok(())
    }
    /// Sends to all that are chosen, each on its own and again if it does not work at once.
    pub fn tell(self: &Arc<Self>, m: Message, to: Option<&[i64]>) {
        let db = self.db.lock();
        let Ok(mut q) = db.prepare("SELECT id, config FROM channels") else { return };
        let Ok(all) = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) else { return };
        for (id, text) in all.flatten() {
            let Ok(c) = serde_json::from_str::<Channel>(&text) else { continue };
            if !c.on || to.is_some_and(|t| !t.contains(&id)) {
                continue;
            }
            let (hub, m) = (self.clone(), m.clone());
            tokio::spawn(async move {
                let mut done = Ok(());
                for wait in [0, 10, 60, 300, 1200] {
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    done = hub.send(&c.way, &m).await;
                    if !matches!(done, Err(Undelivered(_, false))) {
                        break;
                    }
                }
                if let Err(e) = &done {
                    tracing::warn!("a message through {} did not arrive: {}", c.name, e.0);
                }
                let _ = hub.note_channel(id, &done);
            });
        }
    }
    async fn send(&self, way: &Way, m: &Message) -> Result<(), Undelivered> {
        let http = &self.watch.http;
        let link = format!("{}/#monitor{}", self.address(), m.monitor.map(|i| format!("={i}")).unwrap_or_default());
        let mark = match m.tone {
            Tone::Down => "🔴",
            Tone::Warning => "🟡",
            Tone::Fine | Tone::Test => "🟢",
        };
        let plain = format!("{mark} {}\n{}", m.title, m.text);
        let request = match way {
            Way::Push(s) => {
                let body = json!({ "title": m.title, "text": m.text, "tone": m.tone, "monitor": m.monitor, "at": m.at }).to_string();
                let about = self.config.public_url.as_deref().filter(|u| u.starts_with("https://")).unwrap_or("mailto:hub@example.com");
                let (Some(body), Some(sign)) = (push::encrypt(s, body.as_bytes()), self.watch.keys.header(&s.endpoint, about, now())) else {
                    return Err(Undelivered("this browser's keys are not valid".into(), false));
                };
                let r = http.post(&s.endpoint).header("authorization", sign).header("content-encoding", "aes128gcm").header("content-type", "application/octet-stream");
                // A device that was off for a day has better things to do than hear about it.
                r.header("ttl", "86400").header("urgency", if m.tone == Tone::Down { "high" } else { "normal" }).body(body)
            }
            Way::Email { host, port, security, user, password, from, to } => return email(host, *port, security, (user, password), from, to, m, &link).await,
            Way::Telegram { token, chat } => http.post(format!("{}/bot{}/sendMessage", self.watch.telegram, token.trim())).json(&json!({ "chat_id": chat.trim(), "text": plain, "disable_web_page_preview": true })),
            Way::Slack { url } => http.post(url).json(&json!({ "text": plain })),
            Way::Discord { url } => http.post(url).json(&json!({ "content": plain, "allowed_mentions": { "parse": [] } })),
            Way::Ntfy { url, token } => {
                let (server, topic) = url.trim_end_matches('/').rsplit_once('/').unwrap_or((url, ""));
                let tag = match m.tone {
                    Tone::Down => "red_circle",
                    Tone::Warning => "yellow_circle",
                    _ => "green_circle",
                };
                let mut body = json!({ "topic": topic, "title": m.title, "message": m.text, "tags": [tag], "priority": if m.tone == Tone::Down { 5 } else { 3 } });
                if self.config.public_url.is_some() {
                    body["click"] = link.into();
                }
                let r = http.post(server).json(&body);
                if token.is_empty() { r } else { r.bearer_auth(token) }
            }
            Way::Webhook { url } => http.post(url).json(m),
        };
        let answer = request.send().await.map_err(|e| Undelivered(if e.is_timeout() { "no answer".into() } else { e.without_url().to_string() }, false))?;
        let status = answer.status();
        if status.is_success() {
            return Ok(());
        }
        let gone = matches!(way, Way::Push(_)) && matches!(status.as_u16(), 404 | 410);
        let text: String = answer.text().await.unwrap_or_default().chars().take(200).collect();
        Err(Undelivered(format!("it answered {status} {text}").trim().to_owned(), gone))
    }
}
/// Why, and whether the receiver is gone for good.
struct Undelivered(String, bool);

#[allow(clippy::too_many_arguments)]
async fn email(host: &str, port: u16, security: &str, (user, password): (&str, &str), from: &str, to: &str, m: &Message, link: &str) -> Result<(), Undelivered> {
    use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
    let bad = |e: String| Undelivered(e, false);
    let mut mail = lettre::Message::builder().from(from.trim().parse().map_err(|_| bad("the sender is not valid".into()))?).subject(&m.title);
    for t in to.split(',') {
        mail = mail.to(t.trim().parse().map_err(|_| bad("the receiver is not valid".into()))?);
    }
    let mail = mail.header(lettre::message::header::ContentType::TEXT_PLAIN).body(format!("{}\n\n{link}\n", m.text)).map_err(|e| bad(e.to_string()))?;
    let server = match security {
        "none" => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)),
        "starttls" => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host),
        _ => AsyncSmtpTransport::<Tokio1Executor>::relay(host),
    };
    let server = server.map_err(|e| bad(e.to_string()))?;
    #[cfg(target_os = "android")]
    let server = {
        use lettre::transport::smtp::client::{CertificateStore, Tls, TlsParameters};
        let tls = TlsParameters::builder(host.to_owned()).certificate_store(CertificateStore::WebpkiRoots).build().map_err(|e| bad(e.to_string()))?;
        match security {
            "none" => server,
            "starttls" => server.tls(Tls::Required(tls)),
            _ => server.tls(Tls::Wrapper(tls)),
        }
    };
    let mut server = server.port(port).timeout(Some(Duration::from_secs(20)));
    if !user.is_empty() {
        server = server.credentials((user.to_owned(), password.to_owned()).into());
    }
    server.build().send(mail).await.map(|_| ()).map_err(|e| bad(e.to_string()))
}
