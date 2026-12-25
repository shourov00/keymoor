//! A page that anyone may see, if it is switched on: how the chosen things are doing, without
//! their addresses or what exactly went wrong.

use super::{days, now, uptime, Now, DAY};
use crate::store::{set_setting, setting};
use crate::{access, Error, Hub, Result};
use axum::extract::State;
use axum::response::Html;
use axum::Json;
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::sync::Arc;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    on: bool,
    title: String,
    text: String,
    monitors: Vec<i64>,
}
fn load(hub: &Hub) -> Result<Page> {
    Ok(setting(&hub.db.lock(), "status_page")?.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
}
pub async fn settings(_: access::User, State(hub): State<Arc<Hub>>) -> Result<Json<Page>> {
    load(&hub).map(Json)
}
pub async fn set(_: access::User, State(hub): State<Arc<Hub>>, Json(p): Json<Page>) -> Result<Json<Page>> {
    set_setting(&hub.db.lock(), "status_page", &serde_json::to_string(&p).map_err(|e| Error::Internal(e.to_string()))?)?;
    Ok(Json(p))
}
fn safe(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub async fn page(State(hub): State<Arc<Hub>>) -> Result<Html<String>> {
    let p = load(&hub)?;
    if !p.on {
        return Err(Error::NotFound);
    }
    let title = safe(if p.title.trim().is_empty() { "Status" } else { p.title.trim() });
    let live = hub.watch.live.lock();
    let db = hub.db.lock();
    let mut rows = String::new();
    let (mut down, mut all) = (0, 0);
    let today = now() / DAY;
    for id in &p.monitors {
        let Some(l) = live.get(id) else { continue };
        all += 1;
        let (class, word) = match l.state {
            Now::Down => ("bad", "Down"),
            Now::Paused => ("off", "Paused"),
            Now::Waiting => ("off", "Not known yet"),
            Now::Up | Now::Unsure => ("ok", "Up"),
        };
        down += i32::from(l.state == Now::Down);
        let known = days(&db, *id, 0)?;
        let mut bars = String::new();
        for d in today - 89..=today {
            let day = known.as_array().and_then(|k| k.iter().find(|k| k["at"] == d * DAY));
            let share = day.and_then(|d| super::percent(d["up"].as_i64()?, d["down"].as_i64()?));
            let (class, text) = match share {
                None => ("off", "not watched".to_owned()),
                Some(s) => (if s >= 99.9 { "ok" } else if s >= 95.0 { "warn" } else { "bad" }, format!("{s:.1}% up")),
            };
            let ago = today - d;
            let _ = write!(bars, "<i class={class} title=\"{}: {text}\"></i>", if ago == 0 { "today".to_owned() } else { format!("{ago} days ago") });
        }
        let quarter = uptime(&db, *id, 90 * DAY)?.map(|u| format!("{u:.2}% in 90 days")).unwrap_or_default();
        let _ = write!(rows, "<li><div><b>{}</b><span class=\"state {class}\">{word}</span></div><div class=days aria-hidden=true>{bars}</div><small><span>90 days ago</span><span>{quarter}</span><span>today</span></small></li>", safe(&l.config.name));
    }
    let (class, word) = match (all, down) {
        (0, _) => ("off", "Nothing is shown here yet".to_owned()),
        (_, 0) => ("ok", "Everything works".to_owned()),
        (a, d) if a == d => ("bad", "Nothing works at the moment".to_owned()),
        (_, d) => ("bad", if d == 1 { "One thing is down".to_owned() } else { format!("{d} things are down") }),
    };
    let text = safe(&p.text).replace('\n', "<br>");
    Ok(Html(format!(
        "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><meta http-equiv=refresh content=60><title>{title}</title><style>{STYLE}</style>\
         <main><h1>{title}</h1><p class=\"now {class}\">{word}</p>{}<ul>{rows}</ul></main></html>",
        if text.is_empty() { String::new() } else { format!("<p>{text}</p>") }
    )))
}
const STYLE: &str = "
:root{color-scheme:light dark;--bg:#f4f6f7;--card:#fff;--line:#dbe2e5;--text:#12232b;--soft:#586a73;--ok:#0f7a55;--warn:#b87a00;--bad:#c02f3e;--off:#c3cdd2}
@media(prefers-color-scheme:dark){:root{--bg:#101a1e;--card:#182126;--line:#26333a;--text:#e6eef1;--soft:#9aabb3;--ok:#3cc08a;--warn:#e3b341;--bad:#ef7681;--off:#33424a}}
*{box-sizing:border-box;margin:0}body{font:15px/1.5 -apple-system,'Segoe UI',Roboto,sans-serif;background:var(--bg);color:var(--text)}
main{max-width:720px;margin:auto;padding:48px 20px;display:flex;flex-direction:column;gap:20px}h1{font-size:24px;letter-spacing:-.01em}p{color:var(--soft)}
.now{padding:14px 18px;border-radius:12px;color:#fff;font-weight:600}.now.ok{background:#0f7a55}.now.bad{background:#b32c3a}.now.off{background:var(--card);color:var(--soft)}
ul{list-style:none;padding:0;background:var(--card);border:1px solid var(--line);border-radius:12px}li{padding:16px 18px}li+li{border-top:1px solid var(--line)}
li>div{display:flex;justify-content:space-between;gap:12px}.state{font-weight:600;color:var(--soft)}.state.ok{color:var(--ok)}.state.bad{color:var(--bad)}
.days{gap:2px!important;margin:10px 0 6px;height:28px}.days i{flex:1;border-radius:2px;background:var(--off)}.days .ok{background:var(--ok)}.days .warn{background:var(--warn)}.days .bad{background:var(--bad)}
small{display:flex;justify-content:space-between;color:var(--soft)}@media(max-width:560px){.days i:nth-child(-n+45){display:none}small span:first-child{visibility:hidden}}
";
