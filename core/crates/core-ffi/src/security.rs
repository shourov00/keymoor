use crate::{run, Core, CoreError, Result};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;
use vault_model::*;
use web_clients::{LeakCheck, LeakError};

/// Most serious first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum RiskKind {
    Telnet,
    SamePassword,
    OldAlgorithms,
    WeakKey,
    AgentForwarding,
    PasswordLogin,
    UnusedKey,
}

/// Something in a vault that can be opened and changed.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, uniffi::Record)]
pub struct RiskItem {
    pub kind: Kind,
    pub vault_id: String,
    pub id: String,
    pub title: String,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct Risk {
    pub kind: RiskKind,
    pub items: Vec<RiskItem>,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct LeakedPassword {
    pub items: Vec<RiskItem>,
    pub times: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct LeakReport {
    pub checked: u32,
    pub leaked: Vec<LeakedPassword>,
}

impl From<LeakError> for CoreError {
    fn from(e: LeakError) -> Self {
        match e {
            LeakError::Offline => Self::Offline(e.to_string()),
            e => Self::Failed(e.to_string()),
        }
    }
}

fn item(kind: Kind, vault_id: &str, id: &str, title: &str) -> RiskItem {
    RiskItem { kind, vault_id: vault_id.into(), id: id.into(), title: title.into() }
}
fn host_item(h: &vault_store::Entry<Host>) -> RiskItem {
    item(Kind::Host, &h.vault_id, &h.id, if h.value.label.is_empty() { &h.value.address } else { &h.value.label })
}

#[uniffi::export]
impl Core {
    /// What could be safer, without asking anybody.
    pub fn security_risks(&self) -> Result<Vec<Risk>> {
        let mut found: BTreeMap<RiskKind, BTreeSet<RiskItem>> = BTreeMap::new();
        let mut used = HashSet::new();
        let mut note = |s: &Settings| used.extend(s.key_id.iter().chain(s.agent_key_ids.iter().flatten()).cloned());
        let hosts = self.store.list::<Host>(None, Kind::Host)?;
        for h in &hosts {
            note(&h.value.settings);
            let s = self.target(&h.id)?.settings;
            note(&s);
            let mut add = |k| found.entry(k).or_default().insert(host_item(h));
            match s.protocol.unwrap_or_default() {
                Protocol::Telnet => {
                    add(RiskKind::Telnet);
                }
                Protocol::Ssh | Protocol::Mosh => {
                    if s.legacy_algorithms == Some(true) {
                        add(RiskKind::OldAlgorithms);
                    }
                    if s.agent_forwarding == Some(true) {
                        add(RiskKind::AgentForwarding);
                    }
                    if s.key_id.is_none() && s.password.as_ref().is_some_and(|p| !p.is_empty()) {
                        add(RiskKind::PasswordLogin);
                    }
                }
                Protocol::Serial | Protocol::Local => {}
            }
        }
        self.store.list::<Group>(None, Kind::Group)?.iter().for_each(|g| note(&g.value.settings));
        used.extend(self.store.list::<Identity>(None, Kind::Identity)?.into_iter().filter_map(|i| i.value.key_id));
        for k in self.store.list::<SshKey>(None, Kind::Key)? {
            let mut add = |kind| found.entry(kind).or_default().insert(item(Kind::Key, &k.vault_id, &k.id, &k.value.label));
            if net_ssh::keys::is_weak(&k.value.public_key) {
                add(RiskKind::WeakKey);
            }
            if !used.contains(&k.id) {
                add(RiskKind::UnusedKey);
            }
        }
        for items in self.passwords()?.into_values().filter(|i| i.len() > 1) {
            found.entry(RiskKind::SamePassword).or_default().extend(items);
        }
        Ok(found.into_iter().map(|(kind, items)| Risk { kind, items: items.into_iter().collect() }).collect())
    }

    /// Looks up every saved password in the lists of leaked ones. No password leaves the device.
    pub async fn check_leaks(self: Arc<Self>) -> Result<LeakReport> {
        run(async move { self.check_leaks_with(&LeakCheck::default()).await }).await
    }
}

/// How often a password was seen in leaks. It does not leave the device.
#[uniffi::export]
pub async fn times_leaked(password: String) -> Result<u64> {
    run(async move { Ok(LeakCheck::default().times(&password).await?) }).await
}

impl Core {
    pub async fn check_leaks_with(&self, check: &LeakCheck) -> Result<LeakReport> {
        let all = self.passwords()?;
        let checked = all.len() as u32;
        let mut leaked = vec![];
        for (password, items) in all {
            let times = check.times(&password).await?;
            if times > 0 {
                leaked.push(LeakedPassword { items: items.into_iter().collect(), times });
            }
        }
        leaked.sort_by_key(|l| std::cmp::Reverse(l.times));
        Ok(LeakReport { checked, leaked })
    }
    /// Every password of a server, with the places that have it.
    fn passwords(&self) -> Result<BTreeMap<String, BTreeSet<RiskItem>>> {
        let mut all: BTreeMap<String, BTreeSet<RiskItem>> = BTreeMap::new();
        let mut add = |p: &Option<String>, i: &RiskItem| {
            if let Some(p) = p.as_ref().filter(|p| !p.is_empty()) {
                all.entry(p.clone()).or_default().insert(i.clone());
            }
        };
        let mut settings = |s: &Settings, i: RiskItem| [&s.password, &s.telnet_password, &s.proxy_password].into_iter().for_each(|p| add(p, &i));
        self.store.list::<Host>(None, Kind::Host)?.iter().for_each(|h| settings(&h.value.settings, host_item(h)));
        self.store.list::<Group>(None, Kind::Group)?.iter().for_each(|g| settings(&g.value.settings, item(Kind::Group, &g.vault_id, &g.id, &g.value.label)));
        self.store.list::<Identity>(None, Kind::Identity)?.iter().for_each(|i| add(&i.value.password, &item(Kind::Identity, &i.vault_id, &i.id, &i.value.label)));
        Ok(all)
    }
}
