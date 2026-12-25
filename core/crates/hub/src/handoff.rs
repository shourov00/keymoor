//! Google refuses to sign people in inside the window of an app. The app opens its own page in the user's
//! browser instead, and that page hands the result back here. It never leaves this machine.

use crate::access::{random, same_origin, User};
use crate::{Error, Hub, Result};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

const WAITS: Duration = Duration::from_secs(600);

struct Waiting {
    secret: String,
    session: String,
    since: Instant,
    answer: Option<Value>,
}
/// One at a time: asking again ends the one before.
#[derive(Default)]
pub struct Handoff(Mutex<Option<Waiting>>);

pub async fn ask(user: User, State(hub): State<Arc<Hub>>) -> Json<Value> {
    let secret = B64.encode(random::<32>());
    *hub.handoff.0.lock() = Some(Waiting { secret: secret.clone(), session: user.session, since: Instant::now(), answer: None });
    Json(json!({ "secret": secret }))
}

/// The answer, once. Until it is there: 204.
pub async fn fetch(user: User, State(hub): State<Arc<Hub>>) -> Result<(StatusCode, Json<Value>)> {
    let mut w = hub.handoff.0.lock();
    match w.as_mut().filter(|w| w.session == user.session && w.since.elapsed() < WAITS) {
        None => Err(Error::NotFound),
        Some(Waiting { answer: None, .. }) => Ok((StatusCode::NO_CONTENT, Json(Value::Null))),
        Some(Waiting { answer, .. }) => {
            let a = answer.take().unwrap_or_default();
            *w = None;
            Ok((StatusCode::OK, Json(a)))
        }
    }
}

#[derive(Deserialize)]
pub struct Answer {
    secret: String,
    answer: Value,
}
/// From the browser, which has no session here: the secret in its address is what lets it answer, once.
pub async fn answer(State(hub): State<Arc<Hub>>, headers: HeaderMap, Json(a): Json<Answer>) -> Result<StatusCode> {
    if !same_origin(&headers) {
        return Err(Error::Forbidden);
    }
    let mut w = hub.handoff.0.lock();
    let w = w.as_mut().filter(|w| w.since.elapsed() < WAITS && w.answer.is_none() && bool::from(w.secret.as_bytes().ct_eq(a.secret.as_bytes()))).ok_or(Error::Forbidden)?;
    w.answer = Some(a.answer);
    Ok(StatusCode::NO_CONTENT)
}
