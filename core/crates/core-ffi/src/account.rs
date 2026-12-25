use crate::{fail, run, Core, Result, PERSONAL};
use std::sync::Arc;
use vault_model::Kind;
use vault_store::{Role, SyncState, VaultKind, KEYRING_RECORD};
use web_clients::{AccountInfo, LoginProvider, Member, PublishedKey, RemoteRecord, Server, ServerError, SignedIn};

/// Somebody who accepted an invitation and still needs the vault's key.
#[derive(Clone, Debug, uniffi::Record)]
pub struct WaitingMember {
    pub request_id: i64,
    pub name: String,
    pub device: String,
    pub request: Vec<u8>,
    pub created: i64,
}
#[derive(uniffi::Record)]
pub struct JoinedVault {
    pub vault_id: String,
    /// To be told to the owner, by phone or in person.
    pub code: String,
    /// For the iCloud Keychain, so the person's other devices get in too.
    pub credential: Vec<u8>,
}
#[derive(uniffi::Record)]
pub struct KeyDirectory {
    pub handle: Option<String>,
    pub ca: Option<String>,
    pub keys: Vec<PublishedKey>,
    /// Address of the page with the keys.
    pub url: Option<String>,
}

fn role(name: &str) -> Role {
    match name {
        "owner" => Role::Owner,
        "editor" => Role::Editor,
        _ => Role::Viewer,
    }
}
fn version(tag: Option<&[u8]>) -> i64 {
    tag.and_then(|t| t.try_into().ok()).map_or(0, i64::from_le_bytes)
}

impl Core {
    pub(crate) fn server(&self) -> Result<Server> {
        match &*self.server.lock() {
            Some(s) => Ok(s.clone()),
            None => fail("no account server is set up"),
        }
    }

    /// Fetches and merges everything new, waiting up to `wait` seconds for it.
    async fn pull(&self, server: &Server, vault: &str, wait: u32) -> Result<()> {
        let mut wait = wait;
        loop {
            let since = version(self.store.cursor(vault)?.as_deref());
            let c = server.changes(vault, since, wait).await?;
            wait = 0;
            self.take(vault, c.records)?;
            self.store.set_cursor(vault, Some(&c.cursor.to_le_bytes()))?;
            if !c.more {
                return Ok(());
            }
        }
    }
    fn take(&self, vault: &str, mut records: Vec<RemoteRecord>) -> Result<()> {
        // The keyring explains the rest.
        records.sort_by_key(|r| r.id != KEYRING_RECORD);
        for r in records {
            match r.blob {
                Some(b) => {
                    // A record that somebody without the key wrote is ignored.
                    self.apply_remote(vault.into(), r.id, b, Some(r.version.to_le_bytes().to_vec()))?;
                }
                None => {
                    self.store.apply_remote_deletion(vault, &r.id)?;
                    self.platform.data_changed(vec![Kind::Host, Kind::Group]);
                }
            }
        }
        Ok(())
    }

    async fn push(&self, server: &Server, vault: &str) -> Result<()> {
        // A conflict means merging and sending again; more rounds than this means a mistake.
        for _ in 0..200 {
            let pending = self.outgoing(vault)?;
            if pending.is_empty() {
                return Ok(());
            }
            let out: Vec<_> = pending.iter().map(|r| RemoteRecord { id: r.id.clone(), version: version(r.tag.as_deref()), blob: r.blob.clone() }).collect();
            for (r, sent) in server.write(vault, &out).await?.into_iter().zip(pending) {
                if r.ok {
                    self.store.mark_sent(vault, &sent.id, sent.revision, Some(&r.record.version.to_le_bytes()))?;
                } else {
                    self.take(vault, vec![r.record])?;
                }
            }
        }
        fail("the server keeps refusing the changes")
    }

    async fn sync_vault(&self, server: &Server, vault: &str, wait: u32) -> Result<()> {
        self.pull(server, vault, 0).await?;
        let v = self.store.vault(vault)?;
        if v.role != Role::Viewer && matches!(v.state, SyncState::Active | SyncState::Creating) {
            self.push(server, vault).await?;
        }
        if wait > 0 {
            self.pull(server, vault, wait).await?;
        }
        Ok(())
    }
}

#[uniffi::export]
impl Core {
    pub fn use_server(&self, url: String, token: Option<String>) -> Result<()> {
        *self.server.lock() = if url.trim().is_empty() { None } else { Some(Server::new(&url, token)?) };
        Ok(())
    }
    pub fn is_signed_in(&self) -> bool {
        self.server.lock().as_ref().is_some_and(Server::signed_in)
    }

    /// Signs in, or adds a second login to the account when already signed in. `nonce` is the random
    /// text whose SHA-256 was given to Apple or Google.
    pub async fn sign_in(self: Arc<Self>, provider: LoginProvider, id_token: String, nonce: String, code: Option<String>, device: String) -> Result<SignedIn> {
        run(async move {
            let server = self.server()?;
            let r = server.sign_in(provider, &id_token, &nonce, code.as_deref(), &device).await?;
            if r.token.is_some() {
                *self.server.lock() = Some(Server::new(&server.url, r.token.clone())?);
            }
            Ok(r)
        })
        .await
    }
    /// Forgets the token even if the server cannot be told.
    pub async fn sign_out(self: Arc<Self>) -> Result<()> {
        run(async move {
            let server = self.server()?;
            *self.server.lock() = Some(Server::new(&server.url, None)?);
            let _ = server.end_session(None).await;
            Ok(())
        })
        .await
    }
    pub async fn account(self: Arc<Self>) -> Result<AccountInfo> {
        run(async move { Ok(self.server()?.account().await?) }).await
    }
    pub async fn remove_login(self: Arc<Self>, provider: LoginProvider) -> Result<()> {
        run(async move { Ok(self.server()?.remove_login(provider).await?) }).await
    }
    pub async fn end_session(self: Arc<Self>, id: i64) -> Result<()> {
        run(async move { Ok(self.server()?.end_session(Some(id)).await?) }).await
    }
    /// Deletes the account and all server data; this device keeps its data. False if the sign-in
    /// could not be withdrawn at Apple, which people can do in their Apple Account settings.
    pub async fn delete_account(self: Arc<Self>) -> Result<bool> {
        run(async move {
            let server = self.server()?;
            let withdrawn = server.delete_account().await?;
            *self.server.lock() = Some(Server::new(&server.url, None)?);
            for v in self.store.vaults()? {
                if v.kind == VaultKind::Shared && v.role != Role::Owner {
                    self.store.delete_vault(&v.id)?;
                } else if v.kind == VaultKind::Shared {
                    self.store.disable_sync(&v.id)?;
                }
            }
            Ok(withdrawn)
        })
        .await
    }

    /// Prepares the server for the personal vault. Call `enable_sync` as well if the vault is new to
    /// syncing; the first `sync_with_server` finds out whether another device was here before.
    pub async fn sync_personal_vault_on_server(self: Arc<Self>) -> Result<()> {
        run(async move { Ok(self.server()?.create_vault(PERSONAL, false, "").await?) }).await
    }
    /// One round: fetch, merge, send. With `wait_secs` it then stays until something changes
    /// elsewhere or the time is up.
    pub async fn sync_with_server(self: Arc<Self>, vault_id: String, wait_secs: u32) -> Result<()> {
        run(async move { self.sync_vault(&self.server()?, &vault_id, wait_secs).await }).await
    }

    pub async fn refresh_shared_vaults(self: Arc<Self>) -> Result<()> {
        run(async move {
            let remote = self.server()?.vaults().await?;
            for v in remote.iter().filter(|v| v.shared) {
                match self.store.vault(&v.id) {
                    Ok(_) => self.store.set_role(&v.id, role(&v.role))?,
                    Err(_) => self.store.create_vault(&v.id, "Shared vault", VaultKind::Shared, role(&v.role))?,
                }
            }
            for v in self.store.vaults()? {
                // Not mine and no longer offered: the owner deleted it or removed me.
                if v.kind == VaultKind::Shared && v.role != Role::Owner && !remote.iter().any(|r| r.id == v.id) {
                    self.store.delete_vault(&v.id)?;
                }
            }
            self.platform.data_changed(vec![Kind::Host, Kind::Group]);
            Ok(())
        })
        .await
    }

    /// Creates a vault that others can be invited to. The Keychain secret and recovery key come
    /// back as with `enable_sync`.
    pub async fn create_shared_vault(self: Arc<Self>, name: String, my_name: String, device_label: String) -> Result<SharedVault> {
        run(async move {
            let server = self.server()?;
            let id = vault_store::new_id();
            server.create_vault(&id, true, &my_name).await?;
            self.store.create_vault(&id, &name, VaultKind::Shared, Role::Owner)?;
            let secrets = self.store.enable_sync(&id, &device_label)?;
            self.sync_vault(&server, &id, 0).await?;
            Ok(SharedVault { vault_id: id, keychain_secret: secrets.keychain_secret, recovery_key: secrets.recovery_key })
        })
        .await
    }
    /// An invitation link that works once, for a week.
    pub async fn invite_to_vault(self: Arc<Self>, vault_id: String, can_edit: bool) -> Result<String> {
        run(async move {
            let server = self.server()?;
            let name = self.store.vault(&vault_id)?.name;
            let code = server.invite(&vault_id, if can_edit { "editor" } else { "viewer" }).await?;
            // The name follows the `#`, so the server does not learn it.
            Ok(format!("{}/i/{code}#{}", server.url, hex::encode(name)))
        })
        .await
    }
    /// Accepts an invitation and asks the owner for the vault's key.
    pub async fn join_shared_vault(self: Arc<Self>, link: String, my_name: String, device_label: String) -> Result<JoinedVault> {
        run(async move {
            let server = self.server()?;
            let (address, name) = link.trim().split_once('#').unwrap_or((link.trim(), ""));
            let Some((_, code)) = address.rsplit_once("/i/").filter(|(url, _)| *url == server.url) else {
                return fail("this is not an invitation to a vault on your account server");
            };
            let name = hex::decode(name).ok().and_then(|n| String::from_utf8(n).ok()).filter(|n| !n.is_empty()).unwrap_or("Shared vault".into());
            let v = match server.accept_invite(code, &my_name).await {
                Err(ServerError::NotFound) => return fail("this invitation was used already or has expired"),
                r => r?,
            };
            if self.store.vault(&v.id).is_err() {
                self.store.create_vault(&v.id, &name, VaultKind::Shared, role(&v.role))?;
            }
            self.pull(&server, &v.id, 0).await?;
            let ask = self.store.request_access(&v.id, &device_label, Some(&v.member))?;
            server.ask_for_key(&v.id, &ask.record).await?;
            Ok(JoinedVault { vault_id: v.id, code: ask.code, credential: ask.credential })
        })
        .await
    }
    pub async fn waiting_members(self: Arc<Self>, vault_id: String) -> Result<Vec<WaitingMember>> {
        run(async move {
            let list = self.server()?.key_requests(&vault_id).await?;
            Ok(list
                .into_iter()
                .filter_map(|r| {
                    let device = crate::describe_access_request(r.body.clone()).ok()?;
                    Some(WaitingMember { request_id: r.id, name: r.member, device, request: r.body, created: r.created })
                })
                .collect())
        })
        .await
    }
    /// Lets a member read the vault. The code they tell must match their request.
    pub async fn approve_member(self: Arc<Self>, vault_id: String, member: WaitingMember, code: String) -> Result<()> {
        run(async move {
            let server = self.server()?;
            self.store.approve_access(&vault_id, &member.request, &code)?;
            self.sync_vault(&server, &vault_id, 0).await?;
            Ok(server.close_key_request(&vault_id, member.request_id).await?)
        })
        .await
    }
    pub async fn vault_members(self: Arc<Self>, vault_id: String) -> Result<Vec<Member>> {
        run(async move { Ok(self.server()?.members(&vault_id).await?) }).await
    }
    pub async fn set_member_role(self: Arc<Self>, vault_id: String, member_id: String, can_edit: bool) -> Result<()> {
        run(async move { Ok(self.server()?.set_role(&vault_id, &member_id, if can_edit { "editor" } else { "viewer" }).await?) }).await
    }
    /// Shuts a member out and changes the vault's key.
    pub async fn remove_member(self: Arc<Self>, vault_id: String, member_id: String) -> Result<()> {
        run(async move {
            let server = self.server()?;
            server.remove_member(&vault_id, &member_id).await?;
            let is_theirs = |k: &vault_crypto::RecipientKind| matches!(k, vault_crypto::RecipientKind::Member { member_id: m } if *m == member_id);
            for e in self.store.ring_entries(&vault_id)?.into_iter().filter(|e| is_theirs(&e.kind)) {
                self.store.revoke(&vault_id, &e.id)?;
            }
            self.sync_vault(&server, &vault_id, 0).await
        })
        .await
    }
    /// Deletes an own shared vault for everyone, or leaves somebody else's.
    pub async fn leave_shared_vault(self: Arc<Self>, vault_id: String) -> Result<()> {
        run(async move {
            match self.server()?.remove_vault(&vault_id).await {
                Ok(()) | Err(ServerError::NotFound) => {}
                Err(e) => return Err(e.into()),
            }
            self.store.delete_vault(&vault_id)?;
            self.platform.data_changed(vec![Kind::Host, Kind::Group]);
            Ok(())
        })
        .await
    }

    pub async fn key_directory(self: Arc<Self>) -> Result<KeyDirectory> {
        run(async move {
            let server = self.server()?;
            let (handle, ca, keys) = server.directory().await?;
            Ok(KeyDirectory { url: handle.as_ref().map(|h| format!("{}/id/{h}", server.url)), handle, ca, keys })
        })
        .await
    }
    pub async fn claim_directory_name(self: Arc<Self>, name: String, ca: Option<String>) -> Result<()> {
        run(async move { Ok(self.server()?.claim_handle(&name, ca.as_deref()).await?) }).await
    }
    pub async fn give_up_directory_name(self: Arc<Self>) -> Result<()> {
        run(async move { Ok(self.server()?.release_handle().await?) }).await
    }
    pub async fn publish_key(self: Arc<Self>, public_key: String, label: String, certificate: Option<String>) -> Result<i64> {
        run(async move { Ok(self.server()?.publish_key(&public_key, &label, certificate.as_deref()).await?) }).await
    }
    pub async fn unpublish_key(self: Arc<Self>, id: i64) -> Result<()> {
        run(async move { Ok(self.server()?.unpublish_key(id).await?) }).await
    }
}

#[derive(uniffi::Record)]
pub struct SharedVault {
    pub vault_id: String,
    pub keychain_secret: Vec<u8>,
    pub recovery_key: String,
}
