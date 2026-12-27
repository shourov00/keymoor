use crate::{fail, now, run, Core, CoreError, Result, PERSONAL};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use vault_crypto::RecipientKind;
use vault_model::Kind;
use vault_store::{Applied, OutRecord, Role, Store, SyncState, VaultKind, KEYRING_RECORD};
use web_clients::{Base, Endpoints, FirebaseAccount, FirebaseError, FirebaseProject, Firestore, StoredRecord, StoredSession, Write};

/// Records with this in front of their name are devices asking to be let in.
const REQUEST: &str = "request-";
const REQUEST_LIFE: i64 = 60 * 60;
/// Seconds until a quiet device asks whether the vault is still there.
const LOOK_AGAIN: i64 = 600;
/// Records can become visible slightly out of order, so each round looks back a little.
const LOOK_BACK: i64 = 20;
const PAGE: u32 = 100;
/// Seconds between telling the others that this device is in use.
const SHOW: i64 = 15 * 60;
/// Seconds between looks for new sign-ins.
const WATCH: i64 = 5 * 60;
const KNOWN: &str = "sign-ins-known";

impl From<FirebaseError> for CoreError {
    fn from(e: FirebaseError) -> Self {
        match e {
            FirebaseError::Offline => Self::Offline(e.to_string()),
            FirebaseError::SignedOut => Self::Login(e.to_string()),
            e => Self::Failed(e.to_string()),
        }
    }
}

#[derive(Default)]
pub(crate) struct State {
    endpoints: Mutex<Endpoints>,
    open: Mutex<Option<Firestore>>,
    waiting: Mutex<BTreeMap<String, (Vec<u8>, i64)>>,
    /// When the vault was last seen in the database, or 0.
    seen: AtomicI64,
    about: Mutex<DeviceInfo>,
    session: Mutex<Option<String>>,
    shown: AtomicI64,
    watched: AtomicI64,
    quiet: Mutex<Quiet>,
}
/// Firestore bills every record that a round reads, so looking back ends once nothing older can turn up.
#[derive(Default)]
struct Quiet {
    cursor: String,
    since: i64,
    settled: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct DeviceInfo {
    pub label: String,
    pub system: String,
    pub app: String,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SessionInfo {
    device: String,
    #[serde(flatten)]
    about: DeviceInfo,
}
/// Kept on this device, in the encrypted database.
#[derive(Serialize, Deserialize)]
struct Saved {
    project: FirebaseProject,
    account: Option<FirebaseAccount>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FirebaseStatus {
    pub project: FirebaseProject,
    /// Empty before signing in.
    pub uid: String,
    pub email: String,
    pub syncs: bool,
}
/// One sign-in to the account, also a past one. Times are unix seconds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FirebaseSession {
    pub id: String,
    pub about: DeviceInfo,
    pub began: i64,
    pub seen: i64,
    pub ended: Option<i64>,
    /// The device that ended it, if that was another one.
    pub ended_by: Option<String>,
    /// It was told to erase itself, and has done so.
    pub erase: bool,
    pub erased: bool,
    pub is_this_device: bool,
    /// It has a key of the vault, not only the Google account.
    pub opens_vault: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct WaitingDevice {
    pub id: String,
    pub label: String,
    pub at: i64,
}
#[derive(Clone, Debug, Serialize, uniffi::Record)]
pub struct FirebaseRound {
    pub state: SyncState,
    pub waiting: Vec<WaitingDevice>,
    /// Sign-ins since the last look, each reported once.
    pub arrivals: Vec<FirebaseSession>,
}
/// Handed over once, if the vault is new.
#[derive(Clone, Debug, Serialize, uniffi::Record)]
pub struct FirebaseStart {
    pub state: SyncState,
    /// To show to the user and never store.
    pub recovery_key: Option<String>,
    pub keychain_secret: Option<Vec<u8>>,
}

impl Core {
    /// For tests with the emulator that cannot call `use_firebase_endpoints`; not shipped.
    #[cfg(debug_assertions)]
    pub(crate) fn firebase_endpoints_for_tests(&self) {
        let Ok(all) = std::env::var("FIREBASE_TEST_ENDPOINTS") else { return };
        if let [firestore, sign_in] = all.split(' ').collect::<Vec<_>>()[..] {
            self.use_firebase_endpoints(Endpoints { firestore: firestore.into(), identity: sign_in.into(), token: sign_in.into() });
        }
    }
    /// For tests: the next round looks at everything that is otherwise looked at now and then.
    #[doc(hidden)]
    pub fn forget_firebase_timers(&self) {
        self.firebase.shown.store(0, Ordering::Relaxed);
        self.firebase.watched.store(0, Ordering::Relaxed);
        self.firebase.quiet.lock().since = 0;
    }
    #[doc(hidden)]
    pub fn use_firebase_endpoints(&self, e: Endpoints) {
        *self.firebase.endpoints.lock() = e;
    }
    fn saved_firebase(&self) -> Result<Option<Saved>> {
        Ok(self.store.local_setting("firebase")?.and_then(|t| serde_json::from_str(&t).ok()))
    }
    fn save_firebase(&self, s: &Saved) -> Result<()> {
        *self.firebase.open.lock() = None;
        let text = serde_json::to_string(s).map_err(|e| CoreError::Failed(e.to_string()))?;
        Ok(self.store.set_local_setting("firebase", &text)?)
    }
    fn firestore(&self) -> Result<Firestore> {
        let mut open = self.firebase.open.lock();
        if open.is_none() {
            let Some(Saved { project, account: Some(account) }) = self.saved_firebase()? else { return Err(FirebaseError::SignedOut.into()) };
            *open = Some(Firestore::resume(project, self.firebase.endpoints.lock().clone(), account));
        }
        Ok(open.clone().expect("just set"))
    }

    async fn pull_from_firebase(&self, db: &Firestore) -> Result<()> {
        let since = self.store.cursor(PERSONAL)?.and_then(|c| String::from_utf8(c).ok());
        let mut settles = None;
        let mut after = since.map(|at| {
            let mut quiet = self.firebase.quiet.lock();
            if quiet.cursor != at {
                *quiet = Quiet { cursor: at.clone(), since: now(), settled: false };
            }
            let from = if quiet.settled { web_clients::just_after(&at) } else { web_clients::earlier(&at, LOOK_BACK) };
            settles = (now() - quiet.since > LOOK_BACK).then_some(at);
            (from, None)
        });
        loop {
            let page = db.changes(after.as_ref().map(|(at, id): &(String, Option<String>)| (at.as_str(), id.as_deref())), PAGE).await?;
            let more = page.len() == PAGE as usize;
            let Some(last) = page.last() else { break };
            let at = last.at.clone();
            after = Some((at.clone(), Some(last.id.clone())));
            self.take_from_firebase(page)?;
            let known = self.store.cursor(PERSONAL)?.and_then(|c| String::from_utf8(c).ok());
            if known.is_none_or(|k| web_clients::is_later(&at, &k)) {
                self.store.set_cursor(PERSONAL, Some(at.as_bytes()))?;
            }
            if !more {
                break;
            }
        }
        if let Some(at) = settles {
            let mut quiet = self.firebase.quiet.lock();
            quiet.settled = quiet.cursor == at;
        }
        Ok(())
    }
    fn take_from_firebase(&self, mut page: Vec<StoredRecord>) -> Result<()> {
        // The keyring explains the rest.
        page.sort_by_key(|r| r.id != KEYRING_RECORD);
        for r in page {
            if r.id.starts_with(REQUEST) {
                let mut waiting = self.firebase.waiting.lock();
                match r.blob {
                    Some(b) => waiting.insert(r.id, (b, web_clients::unix_seconds(&r.at).unwrap_or(0))),
                    None => waiting.remove(&r.id),
                };
            } else if let Some(b) = r.blob {
                if !self.store.has_seen(PERSONAL, &r.id, r.tag.as_bytes())? {
                    self.apply_remote(PERSONAL.into(), r.id, b, Some(r.tag.into_bytes()))?;
                }
            } else {
                self.apply_remote_deletion(PERSONAL.into(), r.id)?;
            }
        }
        Ok(())
    }

    async fn push_to_firebase(&self, db: &Firestore) -> Result<()> {
        // Names that were used before and are free again.
        let mut free: HashMap<String, String> = HashMap::new();
        for _ in 0..200 {
            let pending = self.outgoing(PERSONAL)?;
            if pending.is_empty() {
                return Ok(());
            }
            let base = |r: &OutRecord| match (&r.blob, &r.tag) {
                (None, _) => Base::Any,
                (_, Some(t)) => Base::Version(String::from_utf8_lossy(t).into_owned()),
                _ => free.get(&r.id).cloned().map_or(Base::New, Base::Version),
            };
            let writes: Vec<_> = pending.iter().map(|r| Write { id: r.id.clone(), blob: r.blob.clone(), base: base(r) }).collect();
            match db.write(&writes).await {
                Ok(tags) => {
                    for (r, tag) in pending.iter().zip(tags) {
                        self.store.mark_sent(PERSONAL, &r.id, r.revision, Some(tag.as_bytes()))?;
                    }
                }
                Err(FirebaseError::Conflict) => {
                    let ids: Vec<_> = pending.iter().map(|r| r.id.as_str()).chain([KEYRING_RECORD]).collect();
                    let there = db.get(&ids).await?;
                    for r in &pending {
                        if r.tag.is_some() && !there.iter().any(|t| t.id == r.id) {
                            if !there.iter().any(|t| t.id == KEYRING_RECORD) {
                                return self.firebase_was_emptied();
                            }
                            self.store.apply_remote_deletion(PERSONAL, &r.id)?;
                        }
                    }
                    for t in there.iter().filter(|t| t.blob.is_none()) {
                        free.insert(t.id.clone(), t.tag.clone());
                    }
                    self.take_from_firebase(there)?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        fail("the database keeps refusing the changes")
    }
    fn firebase_was_emptied<T>(&self) -> Result<T> {
        self.store.reset_sync(PERSONAL)?;
        self.store.set_local_setting("sync", "off")?;
        fail("Your data was deleted from Firebase, so syncing is off. Everything is still on this device")
    }

    fn account_was_deleted<T>(&self) -> Result<T> {
        self.sign_out_of_firebase()?;
        self.firebase_was_emptied()
    }

    /// Makes sure this sign-in is on the list, because the rules only let in those that are.
    async fn show_session(&self, db: &Firestore) -> Result<Option<String>> {
        let listed = self.firebase.session.lock().clone();
        if listed.is_some() && now() - self.firebase.shown.load(Ordering::Relaxed) < SHOW {
            return Ok(listed);
        }
        let id = db.session_id().await?;
        let there = match db.session(&id).await {
            // Rules from before there was a list. Syncing works with them as well.
            Err(FirebaseError::Rules) => {
                db.was_refused();
                return Ok(None);
            }
            r => r?,
        };
        if let Some(s) = there.as_ref().filter(|s| s.ended.is_some()) {
            return Err(self.ended_elsewhere(db, s).await);
        }
        if listed.is_some() && there.is_none() {
            return self.account_was_deleted();
        }
        let me = SessionInfo { device: self.store.device_id(), about: self.firebase.about.lock().clone() };
        db.show_session(&id, &serde_json::to_vec(&me).unwrap_or_default(), there.is_none()).await?;
        if there.is_none() {
            let all = db.sessions(None).await?;
            if let Some(newest) = all.first() {
                self.store.set_local_setting(KNOWN, &newest.began_at)?;
            }
            // An earlier sign-in of this device is over.
            let old = all.into_iter().filter(|s| s.ended.is_none() && s.id != id && info(s).device == me.device);
            db.end_sessions(&id, &old.map(|s| s.id).collect::<Vec<_>>(), false).await?;
        }
        self.firebase.shown.store(now(), Ordering::Relaxed);
        *self.firebase.session.lock() = Some(id.clone());
        Ok(Some(id))
    }
    async fn ended_elsewhere(&self, db: &Firestore, s: &StoredSession) -> CoreError {
        let gone = s.erase.then(|| self.erase_vaults());
        if matches!(gone, Some(Ok(()))) {
            let _ = db.mark_erased(&s.id).await;
        }
        if let Err(e) = self.sign_out_of_firebase() {
            return e;
        }
        match gone {
            Some(Err(e)) => e,
            Some(Ok(())) => CoreError::Login("another device signed this one out and erased its vault".into()),
            None => CoreError::Login("another device signed this one out".into()),
        }
    }
    fn erase_vaults(&self) -> Result<()> {
        for v in self.store.vaults()? {
            self.store.delete_vault(&v.id)?;
        }
        self.store.create_vault(PERSONAL, "Personal", VaultKind::Personal, Role::Owner)?;
        self.store.clear_commands(None)?;
        self.platform.data_changed(vec![Kind::Host, Kind::Group, Kind::Key, Kind::Identity, Kind::Snippet, Kind::SnippetFolder, Kind::PortRule, Kind::KnownHost, Kind::Workspace, Kind::Theme, Kind::SessionLog]);
        Ok(())
    }
    /// A refusal may mean that this sign-in was ended.
    async fn unless_ended<T>(&self, db: &Firestore, r: Result<T>) -> Result<T> {
        if r.is_ok() || !db.was_refused() {
            return r;
        }
        let listed = self.firebase.session.lock().take().is_some();
        let id = db.session_id().await?;
        match db.session(&id).await {
            Ok(Some(s)) if s.ended.is_some() => Err(self.ended_elsewhere(db, &s).await),
            Ok(None) if listed => self.account_was_deleted(),
            _ => r,
        }
    }
    fn describe_sessions(&self, list: Vec<StoredSession>, mine: Option<&str>) -> Result<Vec<FirebaseSession>> {
        let inside: Vec<_> = self.store.ring_entries(PERSONAL)?.into_iter().filter_map(|e| if let RecipientKind::Device { device_id } = e.kind { Some(device_id) } else { None }).collect();
        let labels: HashMap<_, _> = list.iter().map(|s| (s.id.clone(), info(s).about.label)).collect();
        let mut all: Vec<_> = list
            .into_iter()
            .map(|s| {
                let i = info(&s);
                FirebaseSession {
                    is_this_device: mine == Some(&s.id),
                    opens_vault: s.ended.is_none() && inside.contains(&i.device),
                    ended_by: s.ended.is_some().then(|| s.by.clone()).filter(|by| *by != s.id).and_then(|by| labels.get(&by).cloned()),
                    about: i.about,
                    id: s.id,
                    began: s.began,
                    seen: s.seen,
                    ended: s.ended,
                    erase: s.erase,
                    erased: s.erased,
                }
            })
            .collect();
        all.sort_by_key(|s| (s.ended.is_some(), !s.is_this_device, -s.ended.unwrap_or(s.seen)));
        Ok(all)
    }
    async fn arrivals(&self, db: &Firestore, mine: &str) -> Result<Vec<FirebaseSession>> {
        if now() - self.firebase.watched.load(Ordering::Relaxed) < WATCH {
            return Ok(vec![]);
        }
        let known = self.store.local_setting(KNOWN)?.filter(|k| !k.is_empty());
        let mut new = db.sessions(known.as_deref()).await?;
        self.firebase.watched.store(now(), Ordering::Relaxed);
        if let Some(last) = new.first() {
            self.store.set_local_setting(KNOWN, &last.began_at)?;
        }
        let me = self.store.device_id();
        new.retain(|s| s.ended.is_none() && info(s).device != me);
        self.describe_sessions(new, Some(mine))
    }

    async fn firebase_round(&self) -> Result<FirebaseRound> {
        let db = self.firestore()?;
        let r = self.round_with(&db).await;
        self.unless_ended(&db, r).await
    }
    async fn round_with(&self, db: &Firestore) -> Result<FirebaseRound> {
        let session = self.show_session(db).await?;
        let state = || Ok::<_, CoreError>(self.store.vault(PERSONAL)?.state);
        // Another device may have deleted everything. New data must not go into what is left.
        if now() - self.firebase.seen.load(Ordering::Relaxed) > LOOK_AGAIN || self.store.has_pending(PERSONAL)? {
            if self.store.ring_tag(PERSONAL)?.is_some() && db.get(&[KEYRING_RECORD]).await?.is_empty() {
                return self.firebase_was_emptied();
            }
            self.firebase.seen.store(now(), Ordering::Relaxed);
        }
        self.pull_from_firebase(db).await?;
        if matches!(state()?, SyncState::Active | SyncState::Creating) {
            self.push_to_firebase(db).await?;
        }
        let state = state()?;
        let mine = self.request_name();
        let waiting = match state {
            SyncState::Active => {
                let all = self.firebase.waiting.lock();
                let fresh = all.iter().filter(|(id, (_, at))| **id != mine && now() - at < REQUEST_LIFE);
                fresh.filter_map(|(id, (r, at))| Some(WaitingDevice { id: id.clone(), label: Store::describe_request(r).ok()?, at: *at })).collect()
            }
            _ => vec![],
        };
        let arrivals = match session {
            Some(id) => self.arrivals(db, &id).await?,
            None => vec![],
        };
        Ok(FirebaseRound { state, waiting, arrivals })
    }
    async fn start_with(&self, db: &Firestore, device_label: &str, with_keychain: bool) -> Result<FirebaseStart> {
        self.show_session(db).await?;
        let there = db.get(&[KEYRING_RECORD]).await?.into_iter().find(|r| r.blob.is_some());
        let state = self.store.vault(PERSONAL)?.state;
        if state != SyncState::Off {
            self.store.reset_sync(PERSONAL)?;
        }
        let mut start = FirebaseStart { state, recovery_key: None, keychain_secret: None };
        match there {
            Some(ring) => {
                let r = self.store.apply_remote(PERSONAL, &ring.id, ring.blob.as_deref().unwrap_or_default(), Some(ring.tag.as_bytes()))?;
                if r == Applied::Rejected {
                    // This device was in another vault until now. Its data comes along.
                    self.store.disable_sync(PERSONAL)?;
                }
            }
            None => {
                // An attempt that failed half-way starts afresh, because nobody saw its recovery key.
                if matches!(state, SyncState::Locked | SyncState::Creating) {
                    self.store.disable_sync(PERSONAL)?;
                }
                if state != SyncState::Active {
                    if with_keychain {
                        let s = self.store.enable_sync(PERSONAL, device_label)?;
                        (start.recovery_key, start.keychain_secret) = (Some(s.recovery_key), Some(s.keychain_secret));
                    } else {
                        start.recovery_key = Some(self.store.enable_sync_without_keychain(PERSONAL, device_label)?);
                    }
                }
            }
        }
        self.firebase.seen.store(now(), Ordering::Relaxed);
        self.firebase.waiting.lock().clear();
        start.state = self.firebase_round().await?.state;
        if start.state == SyncState::Locked {
            // Another device was first; its keys count.
            (start.recovery_key, start.keychain_secret) = (None, None);
        }
        if state == SyncState::Creating && start.state == SyncState::Active && start.recovery_key.is_none() {
            start.recovery_key = Some(self.store.new_recovery_key(PERSONAL)?);
            start.state = self.firebase_round().await?.state;
        }
        self.store.set_local_setting("sync", "firebase")?;
        Ok(start)
    }
    fn request_name(&self) -> String {
        format!("{REQUEST}{}", self.store.device_id())
    }
}

fn info(s: &StoredSession) -> SessionInfo {
    serde_json::from_slice(&s.info).unwrap_or_default()
}

/// What to paste into the database's rules, so that only this account can use it.
#[uniffi::export]
pub fn firestore_rules(account: String) -> String {
    include_str!("../../../../services/firebase/firestore.rules").replace("YOUR-ACCOUNT-ID", &account)
}

#[uniffi::export]
impl Core {
    pub fn firebase_status(&self) -> Result<Option<FirebaseStatus>> {
        let syncs = self.store.local_setting("sync")?.as_deref() == Some("firebase");
        Ok(self.saved_firebase()?.map(|s| {
            let (uid, email) = s.account.map(|a| (a.uid, a.email)).unwrap_or_default();
            FirebaseStatus { project: s.project, syncs: syncs && !uid.is_empty(), uid, email }
        }))
    }
    /// `config` is what the Firebase console shows for a web app.
    pub fn set_firebase_project(&self, config: String) -> Result<FirebaseProject> {
        let Some(project) = FirebaseProject::parse(&config) else {
            return fail("this is not the configuration of a Firebase web app. It has an apiKey and a projectId");
        };
        if self.saved_firebase()?.is_none_or(|s| s.project != project) {
            self.stop_firebase_sync()?;
            self.save_firebase(&Saved { project: project.clone(), account: None })?;
        }
        Ok(project)
    }
    /// Signs in with an ID token that Google made for one of the project's client ids.
    pub async fn sign_in_to_firebase(self: Arc<Self>, google_id_token: String) -> Result<FirebaseStatus> {
        run(async move {
            let Some(s) = self.saved_firebase()? else { return fail("set up the Firebase project first") };
            let endpoints = self.firebase.endpoints.lock().clone();
            let db = Firestore::sign_in(s.project, endpoints, &google_id_token).await?;
            self.signed_in_to_firebase(db.project, db.account)
        })
        .await
    }
    /// Takes over a sign-in that Google's own code did in a browser.
    pub async fn resume_firebase(self: Arc<Self>, uid: String, email: String, refresh_token: String) -> Result<FirebaseStatus> {
        run(async move {
            let Some(s) = self.saved_firebase()? else { return fail("set up the Firebase project first") };
            let account = FirebaseAccount { uid, email, refresh_token };
            let db = Firestore::resume(s.project, self.firebase.endpoints.lock().clone(), account);
            if db.verify().await? != db.account.uid {
                return fail("this sign-in belongs to another account");
            }
            self.signed_in_to_firebase(db.project, db.account)
        })
        .await
    }
    /// What the other devices see of this one. To be told at every start.
    pub fn describe_device(&self, about: DeviceInfo) {
        let mut now = self.firebase.about.lock();
        if *now != about {
            *now = about;
            self.firebase.shown.store(0, Ordering::Relaxed);
        }
    }
    /// Every sign-in to the account: this one, the other open ones, then those that ended.
    pub async fn firebase_sessions(self: Arc<Self>) -> Result<Vec<FirebaseSession>> {
        run(async move {
            let db = self.firestore()?;
            let r = async {
                let Some(mine) = self.show_session(&db).await? else {
                    return fail("the database has older rules, without a list of devices. Publish the new ones first");
                };
                self.describe_sessions(db.sessions(None).await?, Some(&mine))
            }
            .await;
            self.unless_ended(&db, r).await
        })
        .await
    }
    /// Signed-out devices need to be let in again; with `erase` they also delete the vault when next online.
    /// A new Keychain secret comes back when the old one had to be replaced.
    pub async fn end_firebase_sessions(self: Arc<Self>, ids: Vec<String>, erase: bool) -> Result<Option<Vec<u8>>> {
        run(async move {
            let db = self.firestore()?;
            let r = async {
                let Some(mine) = self.show_session(&db).await? else { return fail("publish the new rules first") };
                let all = db.sessions(None).await?;
                let chosen: Vec<_> = all.iter().filter(|s| s.id != mine && s.ended.is_none() && ids.contains(&s.id)).collect();
                let open: Vec<_> = chosen.iter().map(|s| s.id.clone()).collect();
                db.end_sessions(&mine, &open, erase).await?;
                let mut secret = None;
                if self.store.vault(PERSONAL)?.state == SyncState::Active {
                    let devices: Vec<_> = chosen.iter().map(|s| info(s).device).filter(|d| *d != self.store.device_id()).collect();
                    for e in self.store.ring_entries(PERSONAL)? {
                        if matches!(&e.kind, RecipientKind::Device { device_id } if devices.contains(device_id)) {
                            secret = self.store.revoke(PERSONAL, &e.id)?.or(secret);
                        }
                    }
                    self.push_to_firebase(&db).await?;
                }
                Ok(secret)
            }
            .await;
            self.unless_ended(&db, r).await
        })
        .await
    }
    /// Signs out here, and tells the list if Google can be reached.
    pub async fn leave_firebase(self: Arc<Self>) -> Result<()> {
        run(async move {
            let mine = self.firebase.session.lock().clone();
            if let (Ok(db), Some(mine)) = (self.firestore(), mine) {
                let _ = db.end_sessions(&mine, std::slice::from_ref(&mine), false).await;
            }
            self.sign_out_of_firebase()
        })
        .await
    }
    /// Stops syncing and forgets the account. Everything stays on this device and in the database.
    pub fn sign_out_of_firebase(&self) -> Result<()> {
        self.stop_firebase_sync()?;
        *self.firebase.session.lock() = None;
        self.store.set_local_setting(KNOWN, "")?;
        if let Some(s) = self.saved_firebase()? {
            self.save_firebase(&Saved { project: s.project, account: None })?;
        }
        Ok(())
    }
    pub fn stop_firebase_sync(&self) -> Result<()> {
        if self.store.local_setting("sync")?.as_deref() == Some("firebase") {
            self.store.set_local_setting("sync", "off")?;
        }
        Ok(())
    }

    /// Begins syncing. If the database already holds a vault of this account, this device joins it,
    /// and is locked until it gets the key.
    pub async fn start_firebase_sync(self: Arc<Self>, device_label: String, with_keychain: bool) -> Result<FirebaseStart> {
        run(async move {
            let db = self.firestore()?;
            let r = self.start_with(&db, &device_label, with_keychain).await;
            self.unless_ended(&db, r).await
        })
        .await
    }
    /// One round: fetch, merge, send. Cheap when nothing changed.
    pub async fn sync_with_firebase(self: Arc<Self>) -> Result<FirebaseRound> {
        run(async move { self.firebase_round().await }).await
    }

    /// Asks the user's other devices for the key. The code that comes back must be typed there.
    pub async fn ask_to_join_firebase(self: Arc<Self>, device_label: String) -> Result<String> {
        run(async move {
            let db = self.firestore()?;
            let ask = self.store.request_access(PERSONAL, &device_label, None)?;
            db.write(&[Write { id: self.request_name(), blob: Some(ask.record), base: Base::Any }]).await?;
            Ok(ask.code)
        })
        .await
    }
    /// Lets a waiting device in, or without a code sends it away.
    pub async fn answer_waiting_device(self: Arc<Self>, id: String, code: Option<String>) -> Result<()> {
        run(async move {
            let db = self.firestore()?;
            let request = self.firebase.waiting.lock().get(&id).map(|(r, _)| r.clone());
            let Some(request) = request else { return fail("this device does not wait any more") };
            if let Some(code) = code {
                if self.store.approve_access(PERSONAL, &request, &code).is_err() {
                    return fail("this is not the code the new device shows");
                }
                self.push_to_firebase(&db).await?;
            }
            db.write(&[Write { id: id.clone(), blob: None, base: Base::Any }]).await?;
            self.firebase.waiting.lock().remove(&id);
            Ok(())
        })
        .await
    }

    /// Deletes everything this account has in the database. The devices keep their data.
    pub async fn erase_firebase(self: Arc<Self>) -> Result<()> {
        run(async move {
            self.firestore()?.erase().await?;
            self.store.reset_sync(PERSONAL)?;
            self.stop_firebase_sync()
        })
        .await
    }
    /// Also deletes the list of devices and the account itself, shortly after a sign-in. Not for a project of the
    /// user's own: its rules name the account, and the next sign-in would get another one.
    pub async fn delete_firebase_account(self: Arc<Self>) -> Result<()> {
        run(async move {
            let db = self.firestore()?;
            let r = async {
                let mine = self.show_session(&db).await?;
                db.erase().await?;
                self.store.reset_sync(PERSONAL)?;
                self.stop_firebase_sync()?;
                // The account goes before the list: an ended sign-in could list itself again otherwise.
                db.delete_account().await?;
                match mine {
                    Some(id) => Ok(db.erase_sessions(&id).await?),
                    None => Ok(()),
                }
            }
            .await;
            self.unless_ended(&db, r).await?;
            self.sign_out_of_firebase()
        })
        .await
    }
}

impl Core {
    fn signed_in_to_firebase(&self, project: FirebaseProject, account: FirebaseAccount) -> Result<FirebaseStatus> {
        // The same account again goes on where it was.
        let same = self.saved_firebase()?.and_then(|s| s.account).is_some_and(|a| a.uid == account.uid);
        if !same {
            self.stop_firebase_sync()?;
        }
        self.firebase.seen.store(0, Ordering::Relaxed);
        self.firebase.shown.store(0, Ordering::Relaxed);
        *self.firebase.session.lock() = None;
        self.save_firebase(&Saved { project, account: Some(account) })?;
        Ok(self.firebase_status()?.expect("just saved"))
    }
}

impl Core {
    pub(crate) fn device_name(&self) -> String {
        self.firebase.about.lock().label.clone()
    }
}
