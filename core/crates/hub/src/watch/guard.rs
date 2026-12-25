use super::notify::Tone;
use super::{rows, trouble, App, What, DAY, HOUR};
use crate::store::now;
use crate::{access, Error, Hub, Result};
use axum::extract::{Path, State as Of};
use axum::Json;
use insight::{audit, changes, security_report, Change, Level, LoginReader, SecurityFacts};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::sync::Arc;

fn word(l: Level) -> &'static str {
    match l {
        Level::Danger => "danger",
        Level::Warning => "warning",
        Level::Notice => "notice",
        Level::Fine => "fine",
    }
}

impl Hub {
    fn security(self: &Arc<Self>, id: i64, text: &str) -> Result<()> {
        let at = now();
        let report = security_report(text);
        let mut live = self.watch.live.lock();
        let Some(l) = live.get_mut(&id) else { return Ok(()) };
        if !matches!(l.config.what, What::Server { security: true, .. }) {
            return Ok(());
        }
        let name = l.config.name.clone();
        let mut reader = LoginReader::new(at as f64, report.zone, 24 * 60);
        report.logins.iter().for_each(|line| reader.line(line));
        let logins = reader.finish();
        l.guessing.retain(|_, g| g.1 > at - HOUR);
        if l.guessing.len() > 5000 {
            l.guessing.clear();
        }
        for a in &logins.addresses {
            let g = l.guessing.entry(a.name.clone()).or_default();
            *g = (g.0 + a.count, at);
        }

        let (mut found, mut said) = (vec![], vec![]);
        {
            let db = self.db.lock();
            let old: Option<SecurityFacts> = db.query_row("SELECT facts FROM security WHERE monitor = ?", [id], |r| r.get::<_, String>(0)).optional()?.and_then(|t| serde_json::from_str(&t).ok());
            if logins.failed > 0 {
                db.execute("INSERT INTO failed_logins VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET n = n + ?3", params![id, at - at % HOUR, logins.failed as i64])?;
            }
            // The oldest first.
            for login in logins.logins.iter().rev() {
                let who = format!("{}@{}", login.user, login.address);
                let known = db.execute("UPDATE logins SET last = ?, times = times + 1 WHERE monitor = ? AND who = ?", params![at, id, who])? > 0;
                if !known {
                    db.execute("INSERT INTO logins VALUES (?, ?, ?, ?, 1)", params![id, who, at, at])?;
                }
                let with = if login.method == "publickey" { "a key" } else { "a password" };
                let tries = l.guessing.get(&login.address).map_or(0, |g| g.0);
                if tries >= 5 && login.method != "publickey" {
                    found.push(Change {
                        level: Level::Danger,
                        title: format!("{} logged in after {tries} wrong tries", login.user),
                        text: format!("From {} with {with}. That looks like a guessed password: change it, and look at what was done.", login.address),
                    });
                // Whoever was there while the watching began is not news.
                } else if !known && old.is_some() {
                    found.push(Change {
                        level: Level::Warning,
                        title: format!("{} logged in from a new address", login.user),
                        text: format!("From {} with {with}. Nobody logged in as {} from there since this server is watched.", login.address, login.user),
                    });
                }
            }
            if let Some(mut f) = report.facts {
                if let (false, Some(o)) = (report.counted_updates, &old) {
                    (f.updates, f.security_updates, f.auto_updates) = (o.updates, o.security_updates, o.auto_updates);
                }
                match &old {
                    Some(o) => found.extend(changes(o, &f)),
                    None => {
                        let wrong: Vec<String> = audit(&f).into_iter().filter(|w| w.level <= Level::Warning).map(|w| w.title).collect();
                        db.execute("INSERT INTO events (monitor, at, level, title, text) VALUES (?, ?, 'fine', 'Watching began', '')", params![id, at])?;
                        said.push(if wrong.is_empty() {
                            (Tone::Fine, format!("{name}: its security is watched now"), "Nothing stands out. You hear about new logins and about changes to users, keys and open ports.".to_owned())
                        } else {
                            (Tone::Warning, format!("{name}: its security is watched now"), format!("To look at: {}.", wrong.join("; ")))
                        });
                    }
                }
                let text = serde_json::to_string(&f).map_err(|e| Error::Internal(e.to_string()))?;
                db.execute("INSERT INTO security VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET at = ?2, facts = ?3", params![id, at, text])?;
                let waiting = f.security_updates.unwrap_or(0);
                let wrong = (waiting > 0).then(|| (format!("{name}: security updates wait"), format!("{waiting} security updates are not installed yet.")));
                said.extend(trouble(&db, id, "updates", wrong, || (format!("{name}: security updates are installed"), "None wait any more.".into()), at)?);
            }
            for c in &found {
                db.execute("INSERT INTO events (monitor, at, level, title, text) VALUES (?, ?, ?, ?, ?)", params![id, at, word(c.level), c.title, c.text])?;
            }
        }
        // What got better is kept, but nobody is woken for it.
        let loud: Vec<&Change> = found.iter().filter(|c| c.level <= Level::Warning).collect();
        let tone = if loud.iter().any(|c| c.level == Level::Danger) { Tone::Down } else { Tone::Warning };
        match &loud[..] {
            [] => {}
            [one] => said.push((tone, format!("{name}: {}", one.title), one.text.clone())),
            many => said.push((tone, format!("{name}: {} things changed", many.len()), many.iter().map(|c| format!("• {}", c.title)).collect::<Vec<_>>().join("\n"))),
        }
        self.say(id, l, said);
        Ok(())
    }
}

/// Anyone with the address may call: it is as secret as the token in it.
pub(super) async fn told(Of(hub): App, Path(token): Path<String>, body: axum::body::Bytes) -> Result<&'static str> {
    hub.security(hub.by_token(&token)?, &String::from_utf8_lossy(&body))?;
    Ok("ok\n")
}

pub(super) async fn show(_: access::User, Of(hub): App, Path(id): Path<i64>) -> Result<Json<Value>> {
    let db = hub.db.lock();
    let seen: Option<(i64, String)> = db.query_row("SELECT at, facts FROM security WHERE monitor = ?", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let facts: Option<SecurityFacts> = seen.as_ref().and_then(|s| serde_json::from_str(&s.1).ok());
    let failed = |seconds: i64| db.query_row("SELECT COALESCE(SUM(n), 0) FROM failed_logins WHERE monitor = ? AND at > ?", params![id, now() - seconds], |r| r.get::<_, i64>(0));
    Ok(Json(json!({
        "at": seen.map(|s| s.0),
        "findings": facts.as_ref().map(audit),
        "facts": facts,
        "events": rows(&db, "SELECT at, level, title, text FROM events WHERE monitor = ? ORDER BY id DESC LIMIT 200", params![id], &["at", "level", "title", "text"])?,
        "logins": rows(&db, "SELECT who, first, last, times FROM logins WHERE monitor = ? ORDER BY last DESC LIMIT 100", params![id], &["who", "first", "last", "times"])?,
        "failed_day": failed(DAY)?,
        "failed_week": failed(7 * DAY)?,
    })))
}
