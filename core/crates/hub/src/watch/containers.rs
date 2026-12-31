use super::{close, trouble, Live, Said, What};
use crate::store::now;
use crate::{Hub, Result};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Container {
    pub name: String,
    /// As Docker says it: `running`, `exited`, `restarting`, `paused`, `created` or `dead`.
    pub state: String,
    pub status: String,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Report {
    List { list: Vec<Container> },
    /// Neither Docker nor Podman is on the server.
    Missing,
    /// The agent's user may not ask Docker.
    Closed,
}

#[derive(Default)]
pub struct Containers {
    pub report: Option<Report>,
    /// Those that ran once: only they are missed when they stop.
    ran: HashSet<String>,
}

const KIND: &str = "container:";

/// What the agent put between `@containers` and `@end`, if it did.
pub fn report(body: &[u8]) -> Option<Report> {
    let text = String::from_utf8_lossy(body);
    let mut lines = text.lines().skip_while(|l| *l != "@containers");
    lines.next()?;
    let lines = lines.take_while(|l| *l != "@end");
    let mut list = vec![];
    for l in lines {
        match l.trim() {
            "missing" => return Some(Report::Missing),
            "closed" => return Some(Report::Closed),
            l => {
                let mut w = l.splitn(3, '\t');
                if let (Some(name), Some(state)) = (w.next(), w.next()) {
                    list.push(Container { name: name.to_owned(), state: state.to_owned(), status: w.next().unwrap_or_default().trim().to_owned() });
                }
            }
        }
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Some(Report::List { list })
}

/// What is wrong with one, if it should run.
fn wrong(c: &Container) -> Option<String> {
    match c.state.as_str() {
        "running" if c.status.contains("(unhealthy)") => Some(format!("The container {} runs, but its health check fails.", c.name)),
        "running" | "paused" | "created" => None,
        "restarting" => Some(format!("The container {} keeps restarting.", c.name)),
        _ => Some(format!("The container {} stopped. Docker says: {}.", c.name, c.status)),
    }
}

fn open_kinds(db: &Connection, id: i64) -> rusqlite::Result<Vec<String>> {
    let mut q = db.prepare_cached("SELECT kind FROM incidents WHERE monitor = ? AND kind LIKE 'container%' AND ended IS NULL")?;
    let all = q.query_map([id], |r| r.get(0))?.collect();
    all
}

impl Hub {
    /// Whether the agent of this monitor should send its containers.
    pub(super) fn wants_containers(&self, id: i64) -> bool {
        self.watch.live.lock().get(&id).is_some_and(|l| matches!(l.config.what, What::Server { containers: true, .. }))
    }

    pub(super) fn containers(self: &Arc<Self>, id: i64, body: &[u8]) -> Result<()> {
        let at = now();
        let mut live = self.watch.live.lock();
        let Some(l) = live.get_mut(&id) else { return Ok(()) };
        let db = self.db.lock();
        if !matches!(l.config.what, What::Server { containers: true, .. }) {
            l.containers = Containers::default();
            for kind in open_kinds(&db, id)? {
                close(&db, id, &kind, at)?;
            }
            return Ok(());
        }
        // An agent from before, or the first minute after they were asked for.
        let Some(r) = report(body) else { return Ok(()) };
        let said = judge(&db, id, l, &r, at)?;
        l.containers.report = Some(r);
        drop(db);
        self.say(id, l, said);
        Ok(())
    }
}

fn judge(db: &Connection, id: i64, l: &mut Live, r: &Report, at: i64) -> Result<Vec<Said>> {
    let name = l.config.name.clone();
    let mut said = vec![];
    let unread = match r {
        Report::Missing => Some("Neither Docker nor Podman is on this server, so no containers are watched.".to_owned()),
        Report::Closed => Some("The user the monitor runs as may not use Docker. Add it to the docker group, or watch the security too, which runs as the administrator.".to_owned()),
        Report::List { .. } => None,
    };
    said.extend(trouble(db, id, "containers", unread.map(|t| (format!("{name}: containers cannot be read"), t)), || (format!("{name}: containers can be read again"), "They are watched again.".into()), at)?);
    let Report::List { list } = r else { return Ok(said) };
    let open = open_kinds(db, id)?;
    let ran = &mut l.containers.ran;
    for c in list {
        let kind = format!("{KIND}{}", c.name);
        if c.state == "running" {
            ran.insert(c.name.clone());
        }
        // After the hub started again, an open incident says it ran.
        if !ran.contains(&c.name) && !open.contains(&kind) {
            continue;
        }
        let back = if c.status.contains("(healthy)") { "is healthy again" } else if c.state == "running" { "runs again" } else { "is fine again" };
        let wrong = wrong(c).map(|t| (format!("{name}: {} {}", c.name, if c.state == "running" { "is unhealthy" } else { "stopped" }), t));
        said.extend(trouble(db, id, &kind, wrong, || (format!("{name}: {} {back}", c.name), format!("The container {} runs again.", c.name)), at)?);
    }
    // Removed on purpose, as `docker compose down` does.
    for kind in open.iter().filter(|k| k.starts_with(KIND) && !list.iter().any(|c| k[KIND.len()..] == c.name)) {
        close(db, id, kind, at)?;
        ran.remove(&kind[KIND.len()..]);
    }
    ran.retain(|n| list.iter().any(|c| &c.name == n));
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_agent_sends() {
        assert_eq!(report(b"@facts\nhost x\n@end\n"), None);
        assert_eq!(report(b"@containers\nmissing\n@end\n"), Some(Report::Missing));
        assert_eq!(report(b"@containers\nclosed\n@end"), Some(Report::Closed));
        let got = report(b"@end\n@containers\nweb\trunning\tUp 2 hours (unhealthy)\ndb\texited\tExited (1) 3 minutes ago\n@end\n");
        let Some(Report::List { list }) = got else { panic!("{got:?}") };
        assert_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["db", "web"]);
        assert_eq!(wrong(&list[0]).unwrap(), "The container db stopped. Docker says: Exited (1) 3 minutes ago.");
        assert!(wrong(&list[1]).unwrap().contains("health check"));
        assert_eq!(wrong(&Container { name: "a".into(), state: "running".into(), status: "Up 1 second (health: starting)".into() }), None);
    }
}
