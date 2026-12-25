use crate::time::Clock;
use crate::web::{bucket_size, Count};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Login {
    pub at: f64,
    pub user: String,
    pub address: String,
    pub method: String,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct LoginBucket {
    pub at: f64,
    pub failed: u64,
    pub accepted: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct LoginReport {
    pub from: f64,
    pub to: f64,
    /// Seconds per bucket.
    pub step: f64,
    pub failed: u64,
    pub accepted: u64,
    pub buckets: Vec<LoginBucket>,
    pub addresses: Vec<Count>,
    pub address_count: u64,
    pub users: Vec<Count>,
    /// The newest first.
    pub logins: Vec<Login>,
}

pub struct LoginReader {
    clock: Clock,
    since: f64,
    minutes: HashMap<i64, (u64, u64)>,
    addresses: HashMap<String, u64>,
    users: HashMap<String, u64>,
    /// By connection, which writes several lines about the same attempt: whether a wrong password
    /// was among them.
    attempts: HashMap<String, bool>,
    logins: Vec<Login>,
    failed: u64,
    accepted: u64,
}
impl LoginReader {
    pub fn new(now: f64, utc_offset: i32, minutes: u32) -> Self {
        Self {
            clock: Clock { now, offset: utc_offset.into() },
            since: now - f64::from(minutes) * 60.0,
            minutes: HashMap::new(),
            addresses: HashMap::new(),
            users: HashMap::new(),
            attempts: HashMap::new(),
            logins: vec![],
            failed: 0,
            accepted: 0,
        }
    }
    pub fn line(&mut self, line: &str) {
        let Some((at, n)) = self.clock.leading(line).filter(|t| t.0 >= self.since) else { return };
        let Some((who, text)) = line[n..].split_once("]: ") else { return };
        let Some(pid) = who.rsplit_once('[').filter(|w| w.0.contains("sshd")).map(|w| w.1) else { return };
        if let Some(rest) = text.strip_prefix("Accepted ") {
            let Some((method, rest)) = rest.split_once(" for ") else { return };
            let Some((user, address)) = user_and_address(rest) else { return };
            self.accepted += 1;
            self.minutes.entry((at / 60.0) as i64).or_default().1 += 1;
            self.logins.push(Login { at, user, address, method: method.into() });
            if self.logins.len() > 2000 {
                self.logins.drain(..1000);
            }
            return;
        }
        // Every wrong password counts. Connections that never got that far count once.
        let (rest, each) = if let Some(r) = text.strip_prefix("Failed ") {
            if r.starts_with("none ") {
                return;
            }
            let Some((_, r)) = r.split_once(" for ") else { return };
            (r.strip_prefix("invalid user ").unwrap_or(r), true)
        } else if let Some(r) = text.strip_prefix("Invalid user ") {
            (r, false)
        } else {
            let Some(r) = ["Connection closed by ", "Connection reset by ", "Disconnected from ", "Unable to negotiate with "].iter().find_map(|p| text.strip_prefix(p)) else { return };
            match r.strip_prefix("authenticating user ").or_else(|| r.strip_prefix("invalid user ")) {
                Some(r) => (r, false),
                None => return,
            }
        };
        let Some((user, address)) = user_and_address(rest) else { return };
        if self.attempts.len() > 50_000 {
            self.attempts.clear();
        }
        let key = format!("{pid} {address}");
        let before = self.attempts.get(&key).copied();
        if before.is_some() && !each {
            return;
        }
        self.attempts.insert(key, each);
        // The line about the unknown name came first and was counted for this one.
        if before == Some(false) && text.contains(" for invalid user ") {
            return;
        }
        self.failed += 1;
        self.minutes.entry((at / 60.0) as i64).or_default().0 += 1;
        *self.addresses.entry(address).or_default() += 1;
        *self.users.entry(user).or_default() += 1;
    }
    pub fn finish(mut self) -> LoginReport {
        self.logins.sort_by(|a, b| b.at.total_cmp(&a.at));
        self.logins.truncate(100);
        let (from, to) = (self.since, self.clock.now);
        let step = bucket_size(to - from);
        let buckets = crate::web::buckets(from, to, step, |at| LoginBucket { at, failed: 0, accepted: 0 }, |all, index| {
            for (m, (f, a)) in &self.minutes {
                if let Some(b) = index(*m as f64 * 60.0).and_then(|i| all.get_mut(i)) {
                    b.failed += f;
                    b.accepted += a;
                }
            }
        });
        LoginReport {
            from,
            to,
            step,
            failed: self.failed,
            accepted: self.accepted,
            buckets,
            address_count: self.addresses.len() as u64,
            addresses: crate::web::top(self.addresses, 50),
            users: crate::web::top(self.users, 50),
            logins: self.logins,
        }
    }
}
/// `ann from 1.2.3.4 port 5 ssh2`, and `ann 1.2.3.4 port 5 [preauth]`. A name can hold anything.
fn user_and_address(s: &str) -> Option<(String, String)> {
    let (before, _) = s.rsplit_once(" port ")?;
    let (user, address) = before.rsplit_once(' ')?;
    let user = user.strip_suffix(" from").unwrap_or(if user == "from" { "" } else { user });
    address.contains(['.', ':']).then(|| (user.trim().chars().take(64).collect(), address.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_attempts_once() {
        let mut r = LoginReader::new(1_767_323_100.0, 0, 60);
        for l in [
            "Jan  2 03:04:05 web sshd[1]: Failed password for root from 1.1.1.1 port 1 ssh2",
            "Jan  2 03:04:06 web sshd[1]: Failed password for root from 1.1.1.1 port 1 ssh2",
            "Jan  2 03:04:07 web sshd[1]: Connection closed by authenticating user root 1.1.1.1 port 1 [preauth]",
            "Jan  2 03:04:08 web sshd-session[2]: Invalid user admin from 2.2.2.2 port 9",
            "Jan  2 03:04:09 web sshd-session[2]: Failed password for invalid user admin from 2.2.2.2 port 9 ssh2",
            "Jan  2 03:04:10 web sshd-session[2]: Failed password for invalid user admin from 2.2.2.2 port 9 ssh2",
            "Jan  2 03:04:10 web sshd-session[2]: Disconnected from invalid user admin 2.2.2.2 port 9 [preauth]",
            "Jan  2 03:04:11 web sshd[3]: Connection closed by authenticating user root 1.1.1.1 port 7 [preauth]",
            "Jan  2 03:04:12 web sshd[4]: Accepted publickey for ann from fe80::1 port 5 ssh2: ED25519 SHA256:x",
            "Jan  2 03:04:12 web sshd[4]: Failed none for ann from 3.3.3.3 port 5 ssh2",
            "Jan  2 02:00:00 web sshd[5]: Failed password for root from 1.1.1.1 port 1 ssh2",
            "Jan  2 03:04:13 web cron[5]: Failed password for root from 1.1.1.1 port 1 ssh2",
            "Jan  2 03:04:13 web sshd[6]: Invalid user a from b from 4.4.4.4 port 1",
            "nonsense",
        ] {
            r.line(l);
        }
        let r = r.finish();
        assert_eq!((r.failed, r.accepted, r.address_count), (6, 1, 3));
        assert_eq!(r.addresses.iter().map(|c| (c.name.as_str(), c.count)).collect::<Vec<_>>(), [("1.1.1.1", 3), ("2.2.2.2", 2), ("4.4.4.4", 1)]);
        assert_eq!(r.users.iter().map(|c| (c.name.as_str(), c.count)).collect::<Vec<_>>(), [("root", 3), ("admin", 2), ("a from b", 1)]);
        assert_eq!((r.logins[0].user.as_str(), r.logins[0].address.as_str(), r.logins[0].method.as_str()), ("ann", "fe80::1", "publickey"));
        assert_eq!(r.buckets.iter().map(|b| b.failed).sum::<u64>(), 6);
        assert_eq!(r.step, 60.0);
    }
}
