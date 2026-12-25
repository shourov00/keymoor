//! Signing in with Apple or Google. Only the provider's number for the person is kept: no name, no
//! e-mail address.

use crate::{hash, now, random_token, App, Caller, Error, Result, Shared, User};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::Json;
use jsonwebtoken::{decode, decode_header, encode, jwk::JwkSet, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const SESSION_DAYS: i64 = 180;
#[derive(Default)]
pub struct SigningKeys(tokio::sync::Mutex<HashMap<String, (Instant, JwkSet)>>);

#[derive(Deserialize)]
struct Claims {
    sub: String,
    nonce: Option<String>,
    aud: String,
}
#[derive(Deserialize)]
pub struct SignIn {
    id_token: String,
    /// The random text whose SHA-256 the app gave to the provider. Proves that the token was made
    /// for this sign-in and not taken from elsewhere.
    nonce: String,
    /// Apple only; lets us withdraw the sign-in when the account is deleted.
    code: Option<String>,
    #[serde(default)]
    device: String,
}

impl App {
    async fn signing_keys(&self, url: &str, kid: &str) -> Result<JwkSet> {
        let mut cache = self.signing_keys.0.lock().await;
        if let Some((at, set)) = cache.get(url) {
            let age = at.elapsed();
            // An unknown key id means the provider changed keys; look again, but not all the time.
            if age < Duration::from_secs(3600) && set.find(kid).is_some() || age < Duration::from_secs(30) {
                return Ok(set.clone());
            }
        }
        let get = async { self.http.get(url).send().await?.error_for_status()?.json::<JwkSet>().await };
        let set = get.await.map_err(|_| Error::Upstream("the sign-in service cannot be reached"))?;
        cache.insert(url.into(), (Instant::now(), set.clone()));
        Ok(set)
    }

    async fn verify(&self, s: &SignIn, keys_url: &str, issuers: &[&str], audiences: &[String]) -> Result<Claims> {
        const BAD: Error = Error::Bad("the sign-in could not be verified");
        let kid = decode_header(&s.id_token).ok().and_then(|h| h.kid).ok_or(BAD)?;
        let set = self.signing_keys(keys_url, &kid).await?;
        let key = DecodingKey::from_jwk(set.find(&kid).ok_or(BAD)?).map_err(|_| BAD)?;
        let mut rules = Validation::new(Algorithm::RS256);
        rules.set_audience(audiences);
        rules.set_issuer(issuers);
        rules.set_required_spec_claims(&["exp", "aud", "iss", "sub"]);
        let claims = decode::<Claims>(&s.id_token, &key, &rules).map_err(|_| BAD)?.claims;
        if s.nonce.len() < 16 || claims.nonce.as_deref() != Some(&*hex::encode(Sha256::digest(&s.nonce))) {
            return Err(BAD);
        }
        Ok(claims)
    }

    /// Signs in, creates the account, or, for someone already signed in, adds a second way in.
    fn enter(&self, headers: &HeaderMap, provider: &str, claims: &Claims, refresh: Option<String>, device: &str) -> Result<Json<Value>> {
        let current = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(|t| self.user(t)).transpose()?;
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        let known: Option<i64> =
            tx.query_row("SELECT account FROM logins WHERE provider=?1 AND subject=?2", [provider, &claims.sub], |r| r.get(0)).optional()?;
        let account = match (known, &current) {
            (Some(a), Some(u)) if a != u.account => return Err(Error::Conflict("this login already belongs to another account")),
            (Some(a), _) => a,
            (None, Some(u)) => u.account,
            (None, None) => {
                tx.execute("INSERT INTO accounts(created) VALUES (?1)", [now()])?;
                tx.last_insert_rowid()
            }
        };
        tx.execute(
            "INSERT INTO logins VALUES (?1,?2,?3,?4,?5) ON CONFLICT DO UPDATE SET refresh=coalesce(?4, refresh), client=?5",
            params![provider, claims.sub, account, refresh, claims.aud],
        )?;
        let token = match current {
            Some(_) => None,
            None => {
                let token = random_token();
                let device: String = device.chars().filter(|c| !c.is_control()).take(80).collect();
                tx.execute("DELETE FROM sessions WHERE used<?1", [now() - SESSION_DAYS * 86400])?;
                tx.execute("INSERT INTO sessions(token,account,device,created,used) VALUES (?1,?2,?3,?4,?4)", params![hash(&token), account, device, now()])?;
                Some(token)
            }
        };
        tx.commit()?;
        Ok(Json(json!({ "token": token, "new_account": known.is_none() && token.is_some() })))
    }

    pub(crate) fn user(&self, token: &str) -> Result<User> {
        let db = self.db.lock();
        let found = db
            .prepare_cached("SELECT account, id, used FROM sessions WHERE token=?1 AND used>?2")?
            .query_row(params![hash(token), now() - SESSION_DAYS * 86400], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)?)))
            .optional()?;
        let (account, session, used) = found.ok_or(Error::SignedOut)?;
        if used < now() - 3600 {
            db.execute("UPDATE sessions SET used=?2 WHERE id=?1", [session, now()])?;
        }
        Ok(User { account, session })
    }

    fn apple_secret(&self, client: &str) -> Option<String> {
        let k = self.config.apple_key.as_ref()?;
        let mut h = Header::new(Algorithm::ES256);
        h.kid = Some(k.key_id.clone());
        let claims = json!({ "iss": k.team_id, "iat": now(), "exp": now() + 300, "aud": "https://appleid.apple.com", "sub": client });
        encode(&h, &claims, &EncodingKey::from_ec_pem(k.private_pem.as_bytes()).ok()?).ok()
    }
    async fn apple_refresh_token(&self, client: &str, code: &str) -> Option<String> {
        #[derive(Deserialize)]
        struct Answer {
            refresh_token: String,
        }
        let form = [("client_id", client), ("client_secret", &self.apple_secret(client)?), ("code", code), ("grant_type", "authorization_code")];
        let r = self.http.post(format!("{}/auth/token", self.config.apple_url)).form(&form).send().await.ok()?.error_for_status().ok()?;
        Some(r.json::<Answer>().await.ok()?.refresh_token)
    }
    async fn apple_revoke(&self, client: &str, token: &str) -> bool {
        let Some(secret) = self.apple_secret(client) else { return false };
        let form = [("client_id", client), ("client_secret", &*secret), ("token", token), ("token_type_hint", "refresh_token")];
        let r = self.http.post(format!("{}/auth/revoke", self.config.apple_url)).form(&form).send().await;
        r.is_ok_and(|r| r.status().is_success())
    }
}

pub async fn apple(State(app): Shared, caller: Caller, headers: HeaderMap, Json(s): Json<SignIn>) -> Result<Json<Value>> {
    app.limit(&caller, "sign-in", 20.0)?;
    let claims = app.verify(&s, &format!("{}/auth/keys", app.config.apple_url), &["https://appleid.apple.com"], &app.config.apple_audiences).await?;
    let refresh = match &s.code {
        Some(c) => app.apple_refresh_token(&claims.aud, c).await,
        None => None,
    };
    app.enter(&headers, "apple", &claims, refresh, &s.device)
}

pub async fn google(State(app): Shared, caller: Caller, headers: HeaderMap, Json(s): Json<SignIn>) -> Result<Json<Value>> {
    app.limit(&caller, "sign-in", 20.0)?;
    let issuers = ["https://accounts.google.com", "accounts.google.com"];
    let claims = app.verify(&s, &app.config.google_keys_url, &issuers, &app.config.google_audiences).await?;
    app.enter(&headers, "google", &claims, None, &s.device)
}

#[derive(Serialize)]
struct Session {
    id: i64,
    device: String,
    created: i64,
    used: i64,
    current: bool,
}
pub async fn account(State(app): Shared, user: User) -> Result<Json<Value>> {
    let db = app.db.lock();
    let providers: Vec<String> =
        db.prepare("SELECT DISTINCT provider FROM logins WHERE account=?1 ORDER BY 1")?.query_map([user.account], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let sessions: Vec<Session> = db
        .prepare("SELECT id, device, created, used FROM sessions WHERE account=?1 ORDER BY used DESC")?
        .query_map([user.account], |r| Ok(Session { id: r.get(0)?, device: r.get(1)?, created: r.get(2)?, used: r.get(3)?, current: r.get::<_, i64>(0)? == user.session }))?
        .collect::<Result<_, _>>()?;
    let bytes: i64 = db.query_row("SELECT coalesce(sum(bytes),0) FROM vaults WHERE owner=?1", [user.account], |r| r.get(0))?;
    Ok(Json(json!({ "providers": providers, "sessions": sessions, "bytes": bytes, "quota": app.config.quota })))
}

pub async fn unlink(State(app): Shared, user: User, Path(provider): Path<String>) -> Result<StatusCode> {
    let db = app.db.lock();
    let others: i64 = db.query_row("SELECT count(*) FROM logins WHERE account=?1 AND provider<>?2", params![user.account, provider], |r| r.get(0))?;
    if others == 0 {
        return Err(Error::Conflict("this is the only way into the account"));
    }
    let n = db.execute("DELETE FROM logins WHERE account=?1 AND provider=?2", params![user.account, provider])?;
    if n == 0 { Err(Error::NotFound) } else { Ok(StatusCode::NO_CONTENT) }
}

/// `current` signs this device out.
pub async fn end_session(State(app): Shared, user: User, Path(id): Path<String>) -> Result<StatusCode> {
    let id = if id == "current" { user.session } else { id.parse().map_err(|_| Error::NotFound)? };
    let n = app.db.lock().execute("DELETE FROM sessions WHERE id=?1 AND account=?2", [id, user.account])?;
    if n == 0 { Err(Error::NotFound) } else { Ok(StatusCode::NO_CONTENT) }
}

/// Deletes the account and everything it owns, shared vaults included.
pub async fn delete_account(State(app): Shared, user: User) -> Result<Json<Value>> {
    let tokens: Vec<(Option<String>, String)> = {
        let db = app.db.lock();
        let mut q = db.prepare("SELECT refresh, client FROM logins WHERE account=?1 AND provider='apple'")?;
        let rows = q.query_map([user.account], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    app.db.lock().execute("DELETE FROM accounts WHERE id=?1", [user.account])?;
    let mut withdrawn = true;
    for (token, client) in tokens {
        withdrawn &= match token {
            Some(t) => app.apple_revoke(&client, &t).await,
            None => false,
        };
    }
    // Otherwise the person can remove the app under "Sign in with Apple" in their settings.
    Ok(Json(json!({ "apple_withdrawn": withdrawn })))
}
