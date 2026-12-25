use async_trait::async_trait;
use core_ffi::{ConnectionPrompts, Platform, PlatformError, Secret, SecurityKeyRequest, SecurityKeySignature, TerminalEvents};
use js_sys::{Promise, Uint8Array};
use net_ssh::{HostKeyInfo, KeyboardPrompt, SessionState, StepKind};
use send_wrapper::SendWrapper;
use serde_json::{json, Value};
use std::sync::Arc;
use term_core::ShellEvent;
use vault_model::Kind;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    pub type Page;
    /// `id` is the terminal or task it belongs to, 0 for none.
    #[wasm_bindgen(method)]
    fn event(this: &Page, kind: &str, id: u32, json: &str);
    #[wasm_bindgen(method)]
    fn output(this: &Page, id: u32, data: Uint8Array);
    /// Resolves to JSON text, or to null when the user cancels.
    #[wasm_bindgen(method)]
    fn ask(this: &Page, id: u32, json: &str) -> Promise;
}
impl Clone for Page {
    fn clone(&self) -> Self {
        self.obj.clone().unchecked_into()
    }
}

/// The page with an id. There is one thread, so passing it around is safe.
#[derive(Clone)]
pub struct Link(Arc<SendWrapper<Page>>, u32);
impl Link {
    pub fn new(page: &Page, id: u32) -> Self {
        Self(Arc::new(SendWrapper::new(page.clone())), id)
    }
    pub fn tell(&self, kind: &str, v: &impl serde::Serialize) {
        self.0.event(kind, self.1, &serde_json::to_string(v).unwrap_or_default());
    }
    pub async fn ask(&self, question: Value) -> Option<Value> {
        let page = self.0.clone();
        let id = self.1;
        let answer = SendWrapper::new(async move { JsFuture::from(page.ask(id, &question.to_string())).await.ok()?.as_string() }).await?;
        serde_json::from_str(&answer).ok()
    }
}

pub struct Prompts(Link);
impl Prompts {
    pub fn new(page: &Page, id: u32) -> Self {
        Self(Link::new(page, id))
    }
    async fn secret(&self, q: Value) -> Option<Secret> {
        serde_json::from_value(self.0.ask(q).await?).ok()
    }
}
#[async_trait]
impl ConnectionPrompts for Prompts {
    async fn verify_host_key(&self, info: HostKeyInfo) -> bool {
        self.0.ask(json!({ "ask": "host_key", "info": info })).await == Some(Value::Bool(true))
    }
    async fn username(&self, host: String) -> Option<String> {
        self.0.ask(json!({ "ask": "username", "host": host })).await?.as_str().map(Into::into)
    }
    async fn password(&self, user: String, host: String, failed: bool) -> Option<Secret> {
        self.secret(json!({ "ask": "password", "user": user, "host": host, "failed": failed })).await
    }
    async fn key_passphrase(&self, key: String, failed: bool) -> Option<Secret> {
        self.secret(json!({ "ask": "passphrase", "key": key, "failed": failed })).await
    }
    async fn keyboard_interactive(&self, name: String, instructions: String, prompts: Vec<KeyboardPrompt>) -> Option<Vec<String>> {
        let q = json!({ "ask": "questions", "name": name, "instructions": instructions, "prompts": prompts });
        serde_json::from_value(self.0.ask(q).await?).ok()
    }
    fn banner(&self, text: String) {
        self.0.tell("banner", &text);
    }
    fn step(&self, kind: StepKind, text: String) {
        self.0.tell("step", &json!({ "kind": kind, "text": text }));
    }
}

pub struct Events(Link);
impl Events {
    pub fn new(page: &Page, id: u32) -> Self {
        Self(Link::new(page, id))
    }
}
impl TerminalEvents for Events {
    fn output(&self, data: Vec<u8>) {
        self.0 .0.output(self.0 .1, Uint8Array::from(&data[..]));
    }
    fn state(&self, state: SessionState) {
        self.0.tell("state", &state);
    }
    fn shell(&self, event: ShellEvent) {
        self.0.tell("shell", &event);
    }
    fn password_prompt(&self, asking: bool) {
        self.0.tell("password_prompt", &asking);
    }
}

pub struct Changes(Link);
impl Changes {
    pub fn new(page: &Page) -> Self {
        Self(Link::new(page, 0))
    }
}
#[async_trait]
impl Platform for Changes {
    fn data_changed(&self, kinds: Vec<Kind>) {
        self.0.tell("changed", &kinds);
    }
    async fn sign_with_enclave(&self, _: String, _: String, _: Vec<u8>) -> Result<Vec<u8>, PlatformError> {
        Err(PlatformError::Failed { message: "this key belongs to another device".into() })
    }
    async fn sign_with_security_key(&self, r: SecurityKeyRequest) -> Result<SecurityKeySignature, PlatformError> {
        let request = json!({ "application": r.application, "key_handle": r.key_handle, "data": r.data, "require_pin": r.require_pin });
        let answer = self.0.ask(json!({ "ask": "security_key", "request": request })).await.ok_or(PlatformError::Cancelled)?;
        if let Some(why) = answer["error"].as_str() {
            return Err(PlatformError::Failed { message: why.into() });
        }
        #[derive(serde::Deserialize)]
        struct Signed {
            signature: Vec<u8>,
            flags: u8,
            counter: u32,
        }
        let s: Signed = serde_json::from_value(answer).map_err(|e| PlatformError::Failed { message: e.to_string() })?;
        Ok(SecurityKeySignature { signature: s.signature, flags: s.flags, counter: s.counter })
    }
}
