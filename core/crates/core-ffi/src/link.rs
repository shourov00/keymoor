//! Private access, see [`insight::linked_machines`]. A linked machine is an ordinary host whose address
//! is a port on the server that it is reached through, so every device that has the vault can use it.

use crate::connect::{known_host_address, known_host_id};
use crate::insight::{Finished, Inspector};
use crate::{fail, run, Core, CoreError, Result, PERSONAL};
use ::insight::*;
use net_ssh::{ExecOutput, SshConnection};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use vault_model::{Host, Kind, KnownHost};

/// The address of a linked machine, seen from its server.
const THERE: &str = "127.0.0.1";

#[derive(Clone, Debug, serde::Serialize, uniffi::Record)]
pub struct MachineHost {
    pub server_id: String,
    pub port: u16,
    pub host_id: String,
}
#[derive(Clone, Debug, serde::Serialize, uniffi::Record)]
pub struct MachineInvitation {
    pub id: String,
    /// For a terminal of a Mac or a Linux machine.
    pub unix: String,
    /// For PowerShell, started as an administrator.
    pub windows: String,
}

#[uniffi::export]
impl Core {
    /// Every saved host that is a linked machine. Their servers are the ones to ask for the list.
    pub fn machine_hosts(&self) -> Result<Vec<MachineHost>> {
        let groups = self.group_map()?;
        let hosts = self.store.list::<Host>(None, Kind::Host)?;
        let found = hosts.into_iter().filter(|h| h.value.address.trim() == THERE).filter_map(|h| {
            let s = vault_model::resolve(&h.value, &groups).settings;
            Some(MachineHost { server_id: s.jump_host_ids?.last()?.clone(), port: s.port.unwrap_or(22), host_id: h.id })
        });
        Ok(found.collect())
    }
}

#[uniffi::export]
impl Inspector {
    /// The machines that are reached through this server.
    pub async fn machines(self: Arc<Self>) -> Result<LinkedMachines> {
        run(async move { Ok(linked_machines(&self.output(&look_for_machines(), None).await?.check()?.text())) }).await
    }
    /// Makes `machine` reachable through this server and saves how, as a new host. Both keep what they
    /// had if it does not work.
    pub async fn link_machine(self: Arc<Self>, machine: Arc<Self>) -> Result<String> {
        run(async move {
            if self.host == machine.host {
                return fail("a machine cannot be reached through itself; choose another server");
            }
            let to = self.open().await?;
            let c = machine.core.connection(&machine.host, machine.prompts.clone(), false).await?;
            let kind = if c.server_software().contains("Windows") { MachineKind::Windows } else { MachineKind::Unix };
            if kind == MachineKind::Unix {
                machine.need_root().await?;
            }
            let ask = if kind == MachineKind::Unix { "echo \"$SSH_CONNECTION\"" } else { "$env:SSH_CONNECTION" };
            let seen = machine.on_machine(kind, ask, false).await?.text();
            let sshd = seen.split_whitespace().nth(3).and_then(|p| p.parse().ok()).unwrap_or(22);
            let offer = machine.on_machine(kind, &prepare_connector(kind, sshd, c.username()), true).await?.check()?.text();
            let mut offer = machine_offer(&offer).ok_or_else(|| CoreError::Failed("the machine did not say who it is".into()))?;
            offer.name = Some(machine.core.target(&machine.host)?.host.label).filter(|l| !l.trim().is_empty()).unwrap_or(offer.name);
            let id = new_link_id();
            let port = match self.admit(&id, &offer).await {
                Ok(p) => p,
                Err(e) => {
                    let _ = machine.on_machine(kind, &remove_connector(kind), true).await;
                    return Err(e);
                }
            };
            let started = machine.on_machine(kind, &start_connector(kind, &to, port, sshd), true).await.and_then(Finished::check);
            if let Err(e) = started {
                let _ = self.output(&drop_machine(&id), self.rights()).await;
                return Err(e);
            }
            self.save(&offer, port, Some(&machine.host), c.username())
        })
        .await
    }
    /// For a machine that nothing here reaches: a script to paste there, which then asks to be let in.
    pub async fn invite_machine(self: Arc<Self>) -> Result<MachineInvitation> {
        run(async move {
            let to = self.open().await?;
            let key = net_ssh::keys::generate(net_ssh::keys::KeyType::Ed25519, "", None)?;
            let id = new_link_id();
            self.output(&invite_machine(&id, key.public_key.trim()), self.rights()).await?.check()?;
            let script = |kind| connector_by_hand(kind, &to, &key.private_key);
            Ok(MachineInvitation { id, unix: script(MachineKind::Unix), windows: script(MachineKind::Windows) })
        })
        .await
    }
    pub async fn end_invitation(self: Arc<Self>, id: String) -> Result<()> {
        run(async move { self.output(&end_invitation(checked(&id)?), self.rights()).await?.check().map(drop) }).await
    }
    /// Lets in what the user saw, not what may be on the server by now. Gives the id of the new host.
    pub async fn approve_machine(self: Arc<Self>, asking: AskingMachine) -> Result<String> {
        run(async move {
            self.need_root().await?;
            let port = self.admit(checked(&asking.id)?, &asking.offer).await?;
            // The machine looks for the answer every two seconds.
            net_ssh::rt::sleep(Duration::from_secs(5)).await;
            let _ = self.output(&end_invitation(&asking.id), self.rights()).await;
            self.save(&asking.offer, port, None, &asking.offer.user)
        })
        .await
    }
    /// Saves a machine as a host that another device linked.
    pub fn save_machine(&self, machine: LinkedMachine) -> Result<String> {
        let offer = MachineOffer { name: machine.name, user: machine.user.clone(), ..Default::default() };
        self.save(&offer, machine.port, None, &machine.user)
    }
    /// The machine is not reachable any more, and its hosts are deleted.
    pub async fn drop_machine(self: Arc<Self>, machine: LinkedMachine) -> Result<()> {
        run(async move {
            self.need_root().await?;
            self.output(&drop_machine(checked(&machine.id)?), self.rights()).await?.check()?;
            for h in self.core.machine_hosts()?.iter().filter(|h| h.server_id == self.host && h.port == machine.port) {
                let t = self.core.target(&h.host_id)?;
                self.core.store.delete(&t.vault_id, &t.id)?;
            }
            let name = known_host_address(THERE, machine.port);
            for k in self.core.store.list::<KnownHost>(None, Kind::KnownHost)?.iter().filter(|k| k.value.address == name) {
                self.core.store.delete(&k.vault_id, &k.id)?;
            }
            self.core.platform.data_changed(vec![Kind::Host, Kind::KnownHost]);
            Ok(())
        })
        .await
    }
    /// Takes everything for private access off this server. No machine is reachable through it any more.
    pub async fn close_machines(self: Arc<Self>) -> Result<()> {
        run(async move {
            self.need_root().await?;
            self.output(&close_link_server(), self.rights()).await?.check().map(drop)
        })
        .await
    }
}

fn new_link_id() -> String {
    vault_store::new_id().replace('-', "")[..16].to_owned()
}
fn checked(id: &str) -> Result<&str> {
    if is_link_id(id) { Ok(id) } else { fail("this machine is not known") }
}

impl Inspector {
    async fn need_root(self: &Arc<Self>) -> Result<()> {
        if self.is_root() { Ok(()) } else { self.clone().become_root().await }
    }
    /// Sets the server up, or brings it up to date.
    async fn open(self: &Arc<Self>) -> Result<Meeting> {
        let t = self.core.target(&self.host)?;
        let far = t.settings.jump_host_ids.as_ref().is_some_and(|j| !j.is_empty()) || crate::connect::proxy(&t.settings).is_some();
        if far {
            return fail("choose a server that is reached directly, without a jump host or proxy");
        }
        let address = t.host.address.trim().trim_matches(['[', ']']).to_owned();
        if !is_plain_address(&address) {
            return fail("the address of this server cannot be used here");
        }
        self.need_root().await?;
        let keys = link_keys(&self.output(&open_link_server(), self.rights()).await?.check()?.text());
        if keys.is_empty() {
            return fail("the server did not say which keys it has");
        }
        Ok(Meeting { address, port: t.settings.port.unwrap_or(22), keys })
    }
    async fn admit(&self, id: &str, offer: &MachineOffer) -> Result<u16> {
        let out = self.output(&add_machine(id, offer), self.rights()).await?.check()?.text();
        link_port(&out).map_or_else(|| fail("the server did not take the machine in"), Ok)
    }
    async fn on_machine(&self, kind: MachineKind, script: &str, root: bool) -> Result<Finished> {
        if kind == MachineKind::Unix {
            return self.output(script, if root { self.rights() } else { None }).await;
        }
        let c: SshConnection = self.core.connection(&self.host, self.prompts.clone(), false).await?;
        let mut s = c.exec_stream(&windows_shell()).await?;
        s.write(script.as_bytes()).await?;
        s.finish_input().await;
        let (mut out, mut err) = (vec![], vec![]);
        while let Some(o) = s.next().await? {
            match o {
                ExecOutput::Out(d) if out.len() < 1 << 20 => out.extend(d),
                ExecOutput::Err(d) if err.len() < 1 << 16 => err.extend(d),
                _ => {}
            }
        }
        Ok(Finished::new(s.exit_code(), out, &err))
    }
    /// `like` is the host the machine is already, whose login the new one gets.
    fn save(&self, offer: &MachineOffer, port: u16, like: Option<&str>, user: &str) -> Result<String> {
        let store = &self.core.store;
        let id = vault_store::new_id();
        let (vault, mut host) = match like.map(|l| store.find::<Host>(Kind::Host, l)).transpose()?.flatten() {
            Some(e) => (e.vault_id, Host { label: format!("{} (anywhere)", offer.name), external_id: None, favorite: false, ..e.value }),
            None => (PERSONAL.to_owned(), Host { label: offer.name.clone(), ..Default::default() }),
        };
        host.address = THERE.into();
        host.settings.port = Some(port);
        host.settings.jump_host_ids = Some(vec![self.host.clone()]);
        host.settings.proxy_host = Some(String::new());
        if host.settings.username.is_none() && host.settings.identity_id.is_none() && !user.is_empty() && like.is_none_or(|l| self.core.target(l).is_ok_and(|t| t.settings.username.is_none())) {
            host.settings.username = Some(user.to_owned());
        }
        store.put(&vault, Kind::Host, &id, &host)?;
        if let Some(own) = like.map(|l| self.core.own_login(l.into())).transpose()?.flatten() {
            self.core.set_own_login(id.clone(), Some(own))?;
        }
        let address = known_host_address(THERE, port);
        for k in &offer.host_keys {
            let algorithm = net_ssh::keys::parse_public(k)?.algorithm().as_str().to_owned();
            let fingerprint = net_ssh::keys::fingerprint_of_line(k)?;
            let value = json!(KnownHost { address: address.clone(), algorithm: algorithm.clone(), public_key: k.clone(), fingerprint });
            store.put_values(PERSONAL, Kind::KnownHost, &known_host_id(&address, &algorithm), value.as_object().cloned().unwrap_or_default())?;
        }
        self.core.platform.data_changed(vec![Kind::Host, Kind::KnownHost]);
        Ok(id)
    }
}
