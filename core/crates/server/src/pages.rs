use crate::Shared;
use axum::extract::State;
use axum::http::header;
use axum::response::{Html, IntoResponse};
use axum::Json;
use serde_json::{json, Value};

pub async fn association(State(app): Shared) -> Json<Value> {
    Json(json!({ "applinks": { "details": [{ "appIDs": app.config.links.app_ids, "components": [{ "/": "/s/*" }, { "/": "/i/*" }] }] } }))
}

pub async fn invitation(State(app): Shared) -> impl IntoResponse {
    let l = &app.config.links;
    let name = l.app_name.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let scheme: String = l.scheme.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    // The part after the `#` holds the key. It stays in the browser: this page loads nothing else.
    let page = format!(
        r##"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>{name}</title>
<style>:root{{color-scheme:light dark}}body{{font:17px/1.5 system-ui;max-width:26rem;margin:20vh auto;padding:0 1.5rem}}a{{display:inline-block;margin-top:1rem;padding:.6rem 1.2rem;border-radius:.6rem;background:#0a66d6;color:#fff;text-decoration:none}}</style>
<h1>You are invited</h1><p>This link opens in {name} on a Mac or iPad.</p><a id="open" href="#">Open in {name}</a>
<script>document.getElementById("open").href="{scheme}://open?link="+encodeURIComponent(location.href)</script></html>"##
    );
    let headers = [
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    (headers, Html(page))
}
