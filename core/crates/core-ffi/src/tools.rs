use crate::data::HostEntry;
use crate::{run, Core, Result};
use crate::{fail, CoreError};
use net_ssh::keys::{self, CertificateInfo, KeyInfo, KeyType};
use parking_lot::Mutex;
use russh::keys::ssh_key::{private, public, LineEnding, PrivateKey};
use serde_json::{json, Map};
use std::collections::HashMap;
use std::sync::Arc;
use term_core::{HighlightRule, Highlighter, ThemeColors};
use vault_model::{Host, Kind};
use vault_model::{CloudAccount, CloudProvider, Group};
use web_clients::{AssistContext, Assistant, CommandSuggestion};
use web_clients::{plan_import, CloudClient, ExistingHost, HostChange, Provider};

#[uniffi::export]
pub fn generate_key(kind: KeyType, comment: String, passphrase: Option<String>) -> Result<KeyInfo> {
    Ok(keys::generate(kind, &comment, passphrase.as_deref().filter(|p| !p.is_empty()))?)
}
/// Reads an OpenSSH, PEM or PuTTY key.
#[uniffi::export]
pub fn inspect_key(text: String, passphrase: Option<String>) -> Result<KeyInfo> {
    Ok(keys::import(&text, passphrase.as_deref())?)
}
#[uniffi::export]
pub fn key_needs_passphrase(text: String) -> bool {
    keys::needs_passphrase(&text)
}
#[uniffi::export]
pub fn inspect_certificate(certificate: String, public_key: Option<String>) -> Result<CertificateInfo> {
    Ok(keys::certificate_info(&certificate, public_key.as_deref())?)
}
#[uniffi::export]
pub fn key_fingerprint(public_key: String) -> Result<String> {
    Ok(keys::fingerprint_of_line(&public_key)?)
}
/// OpenSSH line for a Secure Enclave key, from its uncompressed point.
#[uniffi::export]
pub fn enclave_public_key(point: Vec<u8>, comment: String) -> Result<String> {
    Ok(keys::public_key_from_p256_point(&point, &comment)?)
}

#[uniffi::export]
pub fn builtin_themes() -> Vec<ThemeColors> {
    term_core::builtin_themes()
}
/// Reads a theme of iTerm2, Windows Terminal, Ghostty or kitty.
#[uniffi::export]
pub fn parse_theme(name: String, text: String) -> Option<ThemeColors> {
    term_core::import_theme(&name, &text)
}
#[uniffi::export]
pub fn color_contrast(a: String, b: String) -> f64 {
    term_core::contrast(&a, &b)
}
#[uniffi::export]
pub fn default_highlight_rules() -> Vec<HighlightRule> {
    term_core::default_rules()
}

#[uniffi::export]
impl Core {
    /// Colours words in the output of all terminals from now on. No rules switch it off. Returns the
    /// names of rules whose pattern could not be understood.
    pub fn set_highlight_rules(&self, rules: Vec<HighlightRule>) -> Vec<String> {
        let (h, bad) = Highlighter::new(&rules);
        *self.highlighter.write() = (!rules.is_empty()).then(|| Arc::new(h));
        bad
    }
}

/// For the app lock: what to keep in the Keychain instead of the PIN.
#[uniffi::export]
pub fn hash_pin(pin: String) -> Result<Vec<u8>> {
    Ok(vault_crypto::hash_pin(&pin)?)
}
#[uniffi::export]
pub fn check_pin(pin: String, stored: Vec<u8>) -> bool {
    vault_crypto::check_pin(&pin, &stored)
}

/// "The key must be touched" and "the PIN is needed", as OpenSSH notes them.
const TOUCH: u8 = 1;
const VERIFY: u8 = 4;

/// The file OpenSSH writes for a security key: it only holds the handle, which is useless without
/// the key itself. `point` is the raw public key.
pub fn security_key_file(point: &[u8], handle: &[u8], application: &str, pin: bool, comment: &str) -> Result<KeyInfo> {
    let flags = TOUCH | if pin { VERIFY } else { 0 };
    let error = |e: russh::keys::ssh_key::Error| crate::CoreError::Failed(format!("the security key gave an unusable answer: {e}"));
    let pair = if let Ok(k) = <[u8; 32]>::try_from(point) {
        let p = public::SkEd25519::new(public::Ed25519PublicKey(k), application);
        private::KeypairData::SkEd25519(private::SkEd25519::new(p, flags, handle).map_err(error)?)
    } else {
        let p = keys::public_key_from_p256_point(point, "")?;
        let p = public::PublicKey::from_openssh(&p).map_err(error)?;
        let Some(public::EcdsaPublicKey::NistP256(p)) = p.key_data().ecdsa() else { return fail("unexpected kind of key") };
        let p = public::SkEcdsaSha2NistP256::new(*p, application);
        private::KeypairData::SkEcdsaSha2NistP256(private::SkEcdsaSha2NistP256::new(p, flags, handle).map_err(error)?)
    };
    let key = PrivateKey::new(pair, comment).map_err(error)?;
    Ok(keys::import(&key.to_openssh(LineEnding::LF).map_err(error)?, None)?)
}

#[uniffi::export]
pub fn serial_ports() -> Vec<String> {
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    return net_ssh::serial_ports();
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    vec![]
}

/// The programs whose files can be read.
#[uniffi::export]
pub fn import_sources() -> Vec<import_core::ImportSource> {
    import_core::sources()
}
#[uniffi::export]
pub fn export_targets() -> Vec<import_core::ExportTarget> {
    import_core::targets()
}

/// What an import found, to be shown before anything is stored.
#[derive(uniffi::Object)]
pub struct ImportPreview {
    apps: Vec<&'static str>,
    found: Mutex<import_core::Import>,
    already_there: u32,
}
#[derive(Clone, Debug, serde::Serialize, uniffi::Record)]
pub struct ImportSummary {
    /// The programs whose files these are.
    pub apps: Vec<String>,
    /// Passwords are missing: the other program protects them with one of its own.
    pub locked: bool,
    pub hosts: Vec<String>,
    pub groups: u32,
    pub keys: u32,
    pub identities: u32,
    pub snippets: u32,
    pub rules: u32,
    pub known_hosts: u32,
    /// Hosts left out because the vault has them.
    pub already_there: u32,
    pub warnings: Vec<String>,
}
#[uniffi::export]
impl ImportPreview {
    pub fn summary(&self) -> ImportSummary {
        let f = self.found.lock();
        ImportSummary {
            apps: self.apps.iter().map(|a| (*a).to_owned()).collect(),
            locked: f.locked,
            hosts: f.hosts.iter().map(|h| h.value.label.clone()).collect(),
            groups: f.groups.len() as u32,
            keys: f.keys.len() as u32,
            identities: f.identities.len() as u32,
            snippets: f.snippets.len() as u32,
            rules: f.rules.len() as u32,
            known_hosts: f.known_hosts.len() as u32,
            already_there: self.already_there,
            warnings: f.warnings.clone(),
        }
    }
}

impl Core {
    pub fn preview_termius_files(&self, vault: &str, files: &import_core::Files, local_key: &str) -> Result<Arc<ImportPreview>> {
        self.preview(vault, vec!["Termius"], import_core::termius_files(files, local_key)?)
    }
    fn entries<T: serde::de::DeserializeOwned>(&self, vault: &str, kind: Kind) -> Result<Vec<import_core::Entry<T>>> {
        Ok(self.store.list::<T>(Some(vault), kind)?.into_iter().map(|e| import_core::Entry { id: e.id, value: e.value }).collect())
    }
    fn everything(&self, vault: &str) -> Result<import_core::Import> {
        Ok(import_core::Import {
            groups: self.entries(vault, Kind::Group)?,
            hosts: self.entries(vault, Kind::Host)?,
            keys: self.entries(vault, Kind::Key)?,
            identities: self.entries(vault, Kind::Identity)?,
            snippet_folders: self.entries(vault, Kind::SnippetFolder)?,
            snippets: self.entries(vault, Kind::Snippet)?,
            rules: self.entries(vault, Kind::PortRule)?,
            known_hosts: self.entries(vault, Kind::KnownHost)?,
            ..Default::default()
        })
    }
    fn preview(&self, vault: &str, apps: Vec<&'static str>, mut found: import_core::Import) -> Result<Arc<ImportPreview>> {
        let already_there = found.skip_existing(&self.everything(vault)?) as u32;
        Ok(Arc::new(ImportPreview { apps, found: Mutex::new(found), already_there }))
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[uniffi::export]
impl Core {
    /// Reads the database folder of Termius for the desktop. `local_key` is the secret `localKey` that
    /// Termius keeps in the system's keychain; it is not stored.
    pub fn preview_termius(&self, vault_id: String, folder: String, local_key: String) -> Result<Arc<ImportPreview>> {
        self.preview(&vault_id, vec!["Termius"], import_core::termius(std::path::Path::new(&folder), &local_key)?)
    }
}

#[uniffi::export]
impl Core {
    /// Reads files of any known program. `files` are by name, or by path in a folder that was chosen.
    pub fn preview_import(&self, vault_id: String, files: HashMap<String, Vec<u8>>, password: Option<String>) -> Result<Arc<ImportPreview>> {
        let hosts = self.store.list::<Host>(None, Kind::Host)?;
        let addresses = hosts.iter().map(|h| match h.value.settings.port {
            None | Some(22) => h.value.address.to_lowercase(),
            Some(p) => format!("[{}]:{p}", h.value.address.to_lowercase()),
        });
        let (apps, found) = import_core::read(&files.into_iter().collect(), password.as_deref(), &addresses.collect::<Vec<_>>())?;
        self.preview(&vault_id, apps, found)
    }
    /// Stores what a preview showed. A preview can be used once.
    pub fn finish_import(&self, vault_id: String, preview: Arc<ImportPreview>) -> Result<()> {
        let found = std::mem::take(&mut *preview.found.lock());
        self.store.put_many(&vault_id, found.into_items())?;
        self.platform.data_changed(vec![
            Kind::Host, Kind::Group, Kind::Key, Kind::Identity, Kind::Snippet, Kind::SnippetFolder, Kind::PortRule, Kind::KnownHost,
        ]);
        Ok(())
    }

    /// Writes a vault for other programs, several files as one archive. Only with `secrets` does it
    /// hold passwords and private keys, which are then readable for everyone who has the file.
    pub fn export_files(&self, vault_id: String, format: import_core::ExportFormat, secrets: bool) -> Result<import_core::ExportedFile> {
        Ok(import_core::pack(import_core::export(&self.everything(&vault_id)?, format, secrets), "kodescape-shell")?)
    }

    /// Turns a request in plain words into a command for the user to check. Never runs it.
    pub async fn suggest_command(&self, api_key: String, request: String, context: AssistContext) -> Result<CommandSuggestion> {
        run(async move { Ok(Assistant::new(&api_key)?.suggest(&request, &context).await?) }).await
    }
    pub async fn explain_output(&self, api_key: String, question: String, context: AssistContext) -> Result<String> {
        run(async move { Ok(Assistant::new(&api_key)?.explain(&question, &context).await?) }).await
    }
}

/// "Claude" or "ChatGPT", by whose API key it is. Nothing for any other text.
#[uniffi::export]
pub fn assistant_name(api_key: String) -> Option<String> {
    web_clients::assistant_name(&api_key).map(Into::into)
}

/// Whether a command looks like it destroys data or cuts the connection.
#[uniffi::export]
pub fn is_destructive_command(command: String) -> bool {
    web_clients::is_destructive(&command)
}

#[derive(Clone, Debug, serde::Serialize, uniffi::Record)]
pub struct CloudRefresh {
    pub added: u32,
    pub updated: u32,
    /// Hosts the provider no longer lists.
    pub gone: Vec<HostEntry>,
}

// Cloud providers do not answer web pages: see [`CloudClient::through`].
#[cfg(not(target_arch = "wasm32"))]
#[uniffi::export]
impl Core {
    /// Brings a cloud account's group up to date. Servers that are gone are reported, not deleted.
    pub async fn refresh_cloud_account(self: Arc<Self>, account_id: String) -> Result<CloudRefresh> {
        run(async move { self.refresh_cloud(&account_id, &CloudClient::new()).await }).await
    }
}

impl Core {
    pub async fn refresh_cloud(&self, account_id: &str, client: &CloudClient) -> Result<CloudRefresh> {
        let Some(e) = self.store.find::<CloudAccount>(Kind::CloudAccount, account_id)? else { return fail("this account no longer exists") };
        let (vault, a) = (e.vault_id, e.value);
        let secret = a.secret.clone().ok_or(CoreError::Login("the account's secret is not on this device".into()))?;
        let provider = match a.provider {
            CloudProvider::Aws => Provider::Aws {
                access_key: a.client_id.clone(),
                secret_key: secret,
                session_token: None,
                regions: a.region.split([',', ' ']).filter(|r| !r.is_empty()).map(Into::into).collect(),
            },
            CloudProvider::DigitalOcean => Provider::DigitalOcean { token: secret },
            CloudProvider::Azure => Provider::Azure { tenant: a.tenant_id.clone(), client: a.client_id.clone(), secret, subscription: a.subscription_id.clone() },
        };
        let found = client.list(&provider).await?;
        let group_id = match &a.group_id {
            Some(g) if self.store.get::<Group>(&vault, g)?.is_some() => g.clone(),
            _ => {
                let id = vault_store::new_id();
                self.store.put(&vault, Kind::Group, &id, &Group { label: a.label.clone(), cloud_account_id: Some(account_id.into()), ..Default::default() })?;
                self.store.put_values(&vault, Kind::CloudAccount, account_id, Map::from_iter([("group_id".into(), json!(id))]))?;
                id
            }
        };
        let prefix = match a.provider {
            CloudProvider::Aws => "aws:",
            CloudProvider::DigitalOcean => "do:",
            CloudProvider::Azure => "azure:",
        };
        let hosts = self.store.list::<Host>(Some(&vault), Kind::Host)?;
        // Hosts the user moved to another group still belong to the account.
        let mine: Vec<_> = hosts.iter().filter(|h| h.value.external_id.as_deref().is_some_and(|x| x.starts_with(prefix))).collect();
        let existing: Vec<_> = mine.iter().map(|h| ExistingHost { id: h.id.clone(), external_id: h.value.external_id.clone().unwrap_or_default(), address: h.value.address.clone() }).collect();
        let mut r = CloudRefresh { added: 0, updated: 0, gone: vec![] };
        for change in plan_import(&existing, &found, a.use_private_ip) {
            match change {
                HostChange::Add(h) => {
                    let new = Host {
                        label: h.name.clone(),
                        address: h.address(a.use_private_ip).unwrap_or_default().into(),
                        group_id: Some(group_id.clone()),
                        tags: h.tags.clone(),
                        external_id: Some(h.external_id.clone()),
                        ..Default::default()
                    };
                    self.store.put(&vault, Kind::Host, &vault_store::new_id(), &new)?;
                    r.added += 1;
                }
                HostChange::Move { id, address } => {
                    self.store.put_values(&vault, Kind::Host, &id, Map::from_iter([("address".into(), json!(address))]))?;
                    r.updated += 1;
                }
                HostChange::Gone { id } => {
                    // Only those of this account's group: a second account of the same provider has its own.
                    let gone = mine.iter().find(|h| h.id == id && h.value.group_id.as_ref() == Some(&group_id));
                    r.gone.extend(gone.map(|h| HostEntry::from((*h).clone())));
                }
            }
        }
        self.platform.data_changed(vec![Kind::Host, Kind::Group, Kind::CloudAccount]);
        Ok(r)
    }
}
