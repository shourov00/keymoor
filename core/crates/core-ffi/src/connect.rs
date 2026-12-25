use crate::{fail, now, run, Core, CoreError, Platform, Result, SecurityKeyRequest, PERSONAL};
use async_trait::async_trait;
use net_ssh::{
    AgentKey, BuiltInAgent, Credential, ExternalSigner, HostKeyInfo, HostKeyStatus, HostSpec, KeyboardPrompt, KnownKey, NetError,
    Prompter, ProxySpec, Route, SignatureParts, SshConnection, SshOptions, StepKind, WeakConnection,
};
use parking_lot::Mutex;
use serde_json::{json, Map};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use vault_model::{CredentialOverride, Host, Identity, Kind, KnownHost, ProxyKind, Settings, SshKey};
use vault_store::VaultKind;

#[derive(Clone, Debug, serde::Deserialize, uniffi::Record)]
pub struct Secret {
    pub text: String,
    /// Remember it, once it turned out to be right.
    pub save: bool,
}

/// Questions and news while connecting. `None` cancels.
#[uniffi::export(with_foreign)]
#[async_trait]
pub trait ConnectionPrompts: Send + Sync {
    /// True trusts the key and remembers it.
    async fn verify_host_key(&self, info: HostKeyInfo) -> bool;
    async fn username(&self, host: String) -> Option<String>;
    async fn password(&self, user: String, host: String, failed: bool) -> Option<Secret>;
    async fn key_passphrase(&self, key: String, failed: bool) -> Option<Secret>;
    async fn keyboard_interactive(&self, name: String, instructions: String, prompts: Vec<KeyboardPrompt>) -> Option<Vec<String>>;
    fn banner(&self, text: String);
    fn step(&self, kind: StepKind, text: String);
}

#[derive(Clone, Debug, serde::Serialize, uniffi::Record)]
pub struct CommandOutput {
    pub code: Option<u32>,
    pub text: String,
}

/// Connections in use, by host. Terminals, file windows and tunnels to one host share one, so the
/// user logs in once. A connection closes when its last user does.
#[derive(Default)]
pub struct Pool(Mutex<HashMap<String, Arc<tokio::sync::Mutex<Slot>>>>);
#[derive(Default)]
struct Slot {
    /// Of the settings the connection was made with.
    fingerprint: [u8; 32],
    connection: WeakConnection,
}

/// A host with everything its groups and this user's own login contribute.
#[derive(Clone)]
pub(crate) struct Target {
    pub vault_id: String,
    pub id: String,
    pub host: Host,
    pub settings: Settings,
}

pub(crate) fn known_host_address(address: &str, port: u16) -> String {
    let a = address.trim_matches(['[', ']']).to_lowercase();
    if port == 22 { a } else { format!("[{a}]:{port}") }
}
/// The same key for the same server gets the same id on every device, so it is stored once.
pub(crate) fn known_host_id(address: &str, algorithm: &str) -> String {
    format!("known:{}", hex::encode(&Sha256::digest(format!("{address} {algorithm}"))[..16]))
}

impl Core {
    pub(crate) fn target(&self, id: &str) -> Result<Target> {
        let Some(e) = self.store.find::<Host>(Kind::Host, id)? else { return fail("this host no longer exists") };
        let mut settings = vault_model::resolve(&e.value, &self.group_map()?).settings;
        if let Some(own) = self.own_login(id.to_owned())? {
            (settings.username, settings.password, settings.key_id, settings.identity_id) = (own.username, own.password, own.key_id, own.identity_id);
        }
        if let Some(i) = &settings.identity_id {
            if let Some(i) = self.store.find::<Identity>(Kind::Identity, i)? {
                let i = i.value;
                settings.username = settings.username.or(Some(i.username).filter(|u| !u.is_empty()));
                settings.password = settings.password.or(i.password);
                settings.key_id = settings.key_id.or(i.key_id);
            }
        }
        Ok(Target { vault_id: e.vault_id, id: e.id, host: e.value, settings })
    }

    /// The host with its jump hosts, first hop first. A jump host's own jump hosts count for the
    /// first one: the others are reached from it.
    fn chain(&self, id: &str) -> Result<Vec<Target>> {
        let mut chain = vec![self.target(id)?];
        loop {
            let jumps = chain[0].settings.jump_host_ids.clone().unwrap_or_default();
            if jumps.is_empty() {
                return Ok(chain);
            }
            let new = jumps.iter().map(|j| self.target(j)).collect::<Result<Vec<_>>>()?;
            if new.iter().any(|n| chain.iter().any(|c| c.id == n.id)) {
                return fail(format!("the jump hosts of “{}” lead back to themselves", chain[0].host.label));
            }
            chain.splice(0..0, new);
        }
    }

    async fn agent_key(&self, key_id: &str, prompts: &Arc<dyn ConnectionPrompts>) -> Result<Option<AgentKey>> {
        let Some(e) = self.store.find::<SshKey>(Kind::Key, key_id)? else {
            prompts.step(StepKind::Note, "The key chosen for this host no longer exists".into());
            return Ok(None);
        };
        let k = e.value;
        let external = |signer| Ok(Some(AgentKey::External { public: net_ssh::keys::parse_public(&k.public_key)?, signer }));
        if k.storage == vault_model::KeyStorage::SecureEnclave {
            return match k.enclave_tag.clone().filter(|_| k.device_id.as_deref() == Some(&*self.store.device_id())) {
                Some(tag) => external(Arc::new(Enclave { platform: self.platform.clone(), tag, reason: format!("log in with “{}”", k.label) })),
                None => {
                    prompts.step(StepKind::Note, format!("The key “{}” belongs to another device", k.label));
                    Ok(None)
                }
            };
        }
        let Some(text) = &k.private_key else {
            prompts.step(StepKind::Note, format!("The private half of “{}” is not on this device", k.label));
            return Ok(None);
        };
        let mut passphrase = k.passphrase.clone().filter(|p| !p.is_empty());
        let mut asked: Option<Secret> = None;
        if net_ssh::keys::needs_passphrase(text) {
            let mut tries = 0;
            while passphrase.is_none() || net_ssh::keys::import(text, passphrase.as_deref()).is_err() {
                if tries == 3 {
                    return Err(CoreError::Login(format!("the passphrase of “{}” is not right", k.label)));
                }
                let s = prompts.key_passphrase(k.label.clone(), passphrase.is_some()).await.ok_or(CoreError::Cancelled)?;
                passphrase = Some(s.text.clone());
                asked = Some(s);
                tries += 1;
            }
        }
        if let Some(s) = asked.filter(|s| s.save) {
            let _ = self.store.put_values(&e.vault_id, Kind::Key, &e.id, Map::from_iter([("passphrase".into(), json!(s.text))]));
        }
        if k.public_key.starts_with("sk-") {
            return external(Arc::new(SecurityKey { platform: self.platform.clone(), request: security_key(text, passphrase.as_deref())? }));
        }
        Ok(Some(AgentKey::from_text(text, passphrase.as_deref(), k.certificate.as_deref().filter(|c| !c.trim().is_empty()))?))
    }

    async fn route(&self, chain: &[Target], prompts: &Arc<dyn ConnectionPrompts>) -> Result<Route> {
        let known = self.store.list::<KnownHost>(None, Kind::KnownHost)?;
        let mut hops = vec![];
        let mut agent = None;
        for (i, t) in chain.iter().enumerate() {
            let s = &t.settings;
            let key = match &s.key_id {
                Some(k) => self.agent_key(k, prompts).await?,
                None => None,
            };
            if i == chain.len() - 1 && s.agent_forwarding == Some(true) {
                let mut keys: Vec<_> = key.iter().cloned().collect();
                for id in s.agent_key_ids.iter().flatten().filter(|k| Some(*k) != s.key_id.as_ref()) {
                    keys.extend(self.agent_key(id, prompts).await?);
                }
                agent = Some(Arc::new(BuiltInAgent::new(keys)));
            }
            let mut credentials: Vec<_> = key.map(Credential::Key).into_iter().collect();
            credentials.extend(self.store.local_setting("system_agent")?.filter(|p| !p.is_empty()).map(|p| Credential::SystemAgent(p.into())));
            credentials.extend(s.password.clone().filter(|p| !p.is_empty()).map(Credential::Password));
            let port = s.port.unwrap_or(22);
            let address = t.host.address.trim().to_owned();
            if address.is_empty() {
                return fail(format!("“{}” has no address", t.host.label));
            }
            let name = known_host_address(&address, port);
            let defaults = SshOptions::default();
            let secs = |v: Option<u32>, d| v.map_or(d, |s| Duration::from_secs(s.into()));
            hops.push(HostSpec {
                label: if t.host.label.is_empty() { address.clone() } else { t.host.label.clone() },
                address,
                port,
                username: s.username.clone().filter(|u| !u.is_empty()),
                credentials,
                known_keys: known.iter().filter(|k| k.value.address == name).map(|k| KnownKey { public_key: k.value.public_key.clone() }).collect(),
                options: SshOptions {
                    connect_timeout: secs(s.connect_timeout_secs, defaults.connect_timeout),
                    keepalive: secs(s.keepalive_secs, defaults.keepalive),
                    post_quantum: s.post_quantum.unwrap_or(true),
                    legacy_algorithms: s.legacy_algorithms.unwrap_or(false),
                    compression: s.compression.unwrap_or(false),
                },
            });
        }
        Ok(Route { hops, proxy: proxy(&chain[0].settings), agent })
    }

    /// A connection to the host: the one in use, or a new one. `fresh` insists on a new one.
    pub(crate) async fn connection(self: &Arc<Self>, id: &str, prompts: Arc<dyn ConnectionPrompts>, fresh: bool) -> Result<SshConnection> {
        let chain = self.chain(id)?;
        let mut hash = Sha256::new();
        for t in &chain {
            hash.update(format!("{}\0{}\0", t.host.address, serde_json::to_string(&t.settings).unwrap_or_default()));
        }
        let fingerprint: [u8; 32] = hash.finalize().into();
        let slot = self.pool.0.lock().entry(id.to_owned()).or_default().clone();
        // Held while connecting: a second window waits and then shares the result.
        let mut slot = slot.lock().await;
        if let Some(c) = slot.connection.upgrade().filter(|_| !fresh && slot.fingerprint == fingerprint) {
            return Ok(c);
        }
        let route = self.route(&chain, &prompts).await?;
        let asker = Arc::new(Asker { core: self.clone(), chain, prompts, typed: Default::default() });
        let c = SshConnection::connect(&route, asker.clone()).await?;
        asker.remember();
        let _ = self.store.note_connection(&asker.chain.last().expect("the host itself").vault_id, id, now());
        *slot = Slot { fingerprint, connection: c.downgrade() };
        Ok(c)
    }

    /// Finds out once what a server runs, and shows it as the host's icon. Only asks servers that
    /// are known to cope with a second channel: some network devices hang up instead.
    pub(crate) async fn detect_system(&self, c: &SshConnection, t: &Target) -> Option<String> {
        let name = format!("os:{}", t.id);
        if let Some(os) = self.store.local_setting(&name).ok().flatten().filter(|o| !o.is_empty()) {
            return Some(os).filter(|o| o != "unknown");
        }
        let software = c.server_software();
        let os = if software.contains("Windows") {
            "windows".to_owned()
        } else if t.settings.detect_os == Some(false) || !(software.starts_with("OpenSSH") || software.starts_with("dropbear")) {
            return None;
        } else {
            let ask = c.exec("uname -s; cat /etc/os-release 2>/dev/null", b"", 16 * 1024);
            match net_ssh::rt::timeout(Duration::from_secs(5), ask).await {
                Ok(Ok((_, out))) => parse_system(&String::from_utf8_lossy(&out)),
                _ => "unknown".into(),
            }
        };
        let _ = self.store.set_local_setting(&name, &os);
        if os == "unknown" {
            return None;
        }
        if t.host.icon.is_none() {
            let _ = self.store.put_values(&t.vault_id, Kind::Host, &t.id, Map::from_iter([("icon".into(), json!(os))]));
            self.platform.data_changed(vec![Kind::Host]);
        }
        Some(os)
    }
}

#[uniffi::export]
impl Core {
    pub async fn run_command(self: Arc<Self>, host_id: String, command: String, prompts: Arc<dyn ConnectionPrompts>) -> Result<CommandOutput> {
        run(async move {
            let c = self.connection(&host_id, prompts, false).await?;
            let (code, out) = c.exec(&command, b"", 4 << 20).await?;
            Ok(CommandOutput { code, text: String::from_utf8_lossy(&out).into_owned() })
        })
        .await
    }

    /// Adds a public key to `authorized_keys` on a host and makes the host use the key.
    pub async fn install_key(self: Arc<Self>, key_id: String, host_id: String, prompts: Arc<dyn ConnectionPrompts>) -> Result<()> {
        run(async move {
            let Some(key) = self.store.find::<SshKey>(Kind::Key, &key_id)? else { return fail("this key no longer exists") };
            let c = self.connection(&host_id, prompts, false).await?;
            let (code, out) = c.exec(&net_ssh::keys::install_command(&key.value.public_key)?, b"", 4096).await?;
            if code != Some(0) {
                return fail(format!("the server did not accept the key: {}", String::from_utf8_lossy(&out).trim()));
            }
            let t = self.target(&host_id)?;
            let shared = self.store.vault(&t.vault_id)?.kind == VaultKind::Shared;
            let user = t.settings.username.unwrap_or_else(|| c.username().to_owned());
            if shared {
                let own = CredentialOverride { username: Some(user), password: t.settings.password, key_id: Some(key_id), identity_id: None };
                self.set_own_login(host_id, Some(own))?;
            } else {
                let values = json!({ "username": user, "password": t.settings.password, "key_id": key_id, "identity_id": null });
                self.store.put_values(&t.vault_id, Kind::Host, &t.id, values.as_object().cloned().unwrap_or_default())?;
            }
            self.platform.data_changed(vec![Kind::Host]);
            Ok(())
        })
        .await
    }

    pub fn forget_system(&self, host_id: String) -> Result<()> {
        Ok(self.store.set_local_setting(&format!("os:{host_id}"), "")?)
    }
}

pub(crate) fn proxy(s: &Settings) -> Option<ProxySpec> {
    let host = s.proxy_host.clone().filter(|h| !h.trim().is_empty())?;
    let kind = s.proxy_kind.unwrap_or_default();
    Some(ProxySpec {
        host,
        port: s.proxy_port.unwrap_or(if kind == ProxyKind::Http { 8080 } else { 1080 }),
        kind: if kind == ProxyKind::Http { net_ssh::ProxyKind::Http } else { net_ssh::ProxyKind::Socks5 },
        username: s.proxy_username.clone().filter(|u| !u.is_empty()),
        password: s.proxy_password.clone(),
    })
}

fn parse_system(text: &str) -> String {
    let id = text.lines().find_map(|l| l.strip_prefix("ID=")).map(|v| v.trim_matches(['"', '\'']).to_lowercase());
    match (text.lines().next().unwrap_or("").trim(), id) {
        ("Darwin", _) => "macos".into(),
        ("Linux", Some(id)) if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) => id,
        ("Linux", _) => "linux".into(),
        (s @ ("FreeBSD" | "OpenBSD" | "NetBSD" | "SunOS" | "AIX" | "HP-UX" | "DragonFly"), _) => s.to_lowercase(),
        (s, _) if s.starts_with("CYGWIN") || s.starts_with("MINGW") || s.starts_with("MSYS") => "windows".into(),
        _ => "unknown".into(),
    }
}

struct Enclave {
    platform: Arc<dyn Platform>,
    tag: String,
    reason: String,
}
#[async_trait]
impl ExternalSigner for Enclave {
    async fn sign(&self, data: Vec<u8>) -> std::result::Result<SignatureParts, String> {
        let s = self.platform.sign_with_enclave(self.tag.clone(), self.reason.clone(), data).await;
        s.map(SignatureParts::EcdsaP256Der).map_err(|e| e.to_string())
    }
}

struct SecurityKey {
    platform: Arc<dyn Platform>,
    request: SecurityKeyRequest,
}
#[async_trait]
impl ExternalSigner for SecurityKey {
    async fn sign(&self, data: Vec<u8>) -> std::result::Result<SignatureParts, String> {
        let s = self.platform.sign_with_security_key(SecurityKeyRequest { data, ..self.request.clone() }).await.map_err(|e| e.to_string())?;
        Ok(SignatureParts::SecurityKey { signature: s.signature, flags: s.flags, counter: s.counter })
    }
}

pub(crate) fn security_key(text: &str, passphrase: Option<&str>) -> Result<SecurityKeyRequest> {
    use russh::keys::ssh_key::private::KeypairData;
    let key = russh::keys::decode_secret_key(text, passphrase).map_err(|e| CoreError::Failed(e.to_string()))?;
    let (application, handle, flags) = match key.key_data() {
        KeypairData::SkEd25519(k) => (k.public().application().to_owned(), k.key_handle().to_vec(), k.flags()),
        KeypairData::SkEcdsaSha2NistP256(k) => (k.public().application().to_owned(), k.key_handle().to_vec(), k.flags()),
        _ => return fail("this is not a security key"),
    };
    // 4: "verify-required" in OpenSSH.
    Ok(SecurityKeyRequest { application, key_handle: handle, data: vec![], require_pin: flags & 4 != 0 })
}

struct Asker {
    core: Arc<Core>,
    chain: Vec<Target>,
    prompts: Arc<dyn ConnectionPrompts>,
    /// Address, user and password, saved once the login worked.
    typed: Mutex<Vec<(String, String, String)>>,
}

impl Asker {
    fn remember(&self) {
        for (address, user, password) in self.typed.lock().drain(..) {
            let Some(t) = self.chain.iter().find(|t| t.host.address.trim() == address) else { continue };
            let shared = self.core.store.vault(&t.vault_id).is_ok_and(|v| v.kind == VaultKind::Shared);
            let _ = if shared {
                let own = CredentialOverride { username: Some(user), password: Some(password), key_id: t.settings.key_id.clone(), identity_id: None };
                self.core.set_own_login(t.id.clone(), Some(own))
            } else if let Some(i) = &t.settings.identity_id {
                let vault = self.core.store.find::<Identity>(Kind::Identity, i).ok().flatten().map(|e| e.vault_id);
                let values = Map::from_iter([("password".into(), json!(password))]);
                vault.map_or(Ok(()), |v| self.core.store.put_values(&v, Kind::Identity, i, values).map_err(Into::into))
            } else {
                // All of them, because a host's own login replaces the inherited one as a whole.
                let values = json!({ "username": user, "password": password, "key_id": t.settings.key_id });
                self.core.store.put_values(&t.vault_id, Kind::Host, &t.id, values.as_object().cloned().unwrap_or_default()).map_err(Into::into)
            };
        }
        self.core.platform.data_changed(vec![Kind::Host]);
    }
}

#[async_trait]
impl Prompter for Asker {
    async fn verify_host_key(&self, info: HostKeyInfo) -> bool {
        let changed = matches!(info.status, HostKeyStatus::Changed { .. });
        if !self.prompts.verify_host_key(info.clone()).await {
            return false;
        }
        let address = known_host_address(&info.address, info.port);
        if changed {
            for k in self.core.store.list::<KnownHost>(None, Kind::KnownHost).unwrap_or_default() {
                if k.value.address == address {
                    let _ = self.core.store.delete(&k.vault_id, &k.id);
                }
            }
        }
        let id = known_host_id(&address, &info.algorithm);
        let entry = KnownHost { address, algorithm: info.algorithm, public_key: info.public_key, fingerprint: info.fingerprint };
        let _ = self.core.store.put(PERSONAL, Kind::KnownHost, &id, &entry);
        self.core.platform.data_changed(vec![Kind::KnownHost]);
        true
    }
    async fn username(&self, host: String) -> Option<String> {
        self.prompts.username(host).await
    }
    async fn password(&self, user: String, host: String, failed: bool) -> Option<String> {
        let s = self.prompts.password(user.clone(), host.clone(), failed).await?;
        let mut typed = self.typed.lock();
        typed.retain(|(h, ..)| *h != host);
        if s.save {
            typed.push((host, user, s.text.clone()));
        }
        Some(s.text)
    }
    async fn keyboard_interactive(&self, name: String, instructions: String, prompts: Vec<KeyboardPrompt>) -> Option<Vec<String>> {
        self.prompts.keyboard_interactive(name, instructions, prompts).await
    }
    fn banner(&self, text: String) {
        self.prompts.banner(text);
    }
    fn step(&self, kind: StepKind, text: String) {
        self.prompts.step(kind, text);
    }
}

/// Whether trying the same thing on a new connection could help: servers limit the number of
/// channels per connection.
pub(crate) fn channel_refused(e: &NetError) -> bool {
    matches!(e, NetError::Refused(_) | NetError::Ssh(_) | NetError::Lost(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems() {
        assert_eq!(parse_system("Linux\nNAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n"), "ubuntu");
        assert_eq!(parse_system("Linux\nID=\"rocky\"\n"), "rocky");
        assert_eq!(parse_system("Linux\nID=\"../x\"\n"), "linux");
        assert_eq!(parse_system("Darwin\n"), "macos");
        assert_eq!(parse_system("% Invalid input"), "unknown");
    }
}
