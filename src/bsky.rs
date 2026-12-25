//! Optional cross-posting to Bluesky through the XRPC API (no PDS needed).

use crate::{db::Link, util::*};
use serde_json::{json, Value};
use worker::js_sys::Uint8Array;
use worker::wasm_bindgen::JsValue;
use worker::*;

struct Session {
    service: String,
    jwt: String,
    did: String,
}

async fn send(url: &str, token: Option<&str>, ct: &str, body: JsValue) -> Result<Value> {
    let h = Headers::new();
    h.set("content-type", ct)?;
    if let Some(t) = token {
        h.set("authorization", &format!("Bearer {t}"))?;
    }
    let mut init = RequestInit::new();
    init.with_method(Method::Post).with_headers(h).with_body(Some(body));
    let mut r = Fetch::Request(Request::new_with_init(url, &init)?).send().await?;
    let text = r.text().await?;
    if r.status_code() >= 400 {
        return Err(rust_err(format!("{url}: {} {text}", r.status_code())));
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

async fn xrpc(s: &Session, nsid: &str, body: &Value) -> Result<Value> {
    send(
        &format!("{}/xrpc/{nsid}", s.service),
        Some(&s.jwt),
        "application/json",
        JsValue::from_str(&body.to_string()),
    )
    .await
}

async fn login(env: &Env) -> Result<Option<Session>> {
    let (Ok(handle), Ok(pw)) = (env.secret("BSKY_HANDLE"), env.secret("BSKY_APP_PASSWORD")) else {
        return Ok(None);
    };
    let service = env
        .var("BSKY_SERVICE")
        .map(|v| v.to_string())
        .unwrap_or_else(|_| "https://bsky.social".into());
    let r = send(
        &format!("{service}/xrpc/com.atproto.server.createSession"),
        None,
        "application/json",
        JsValue::from_str(&json!({ "identifier": handle.to_string(), "password": pw.to_string() }).to_string()),
    )
    .await?;
    Ok(Some(Session {
        service,
        jwt: r["accessJwt"].as_str().unwrap_or_default().to_string(),
        did: r["did"].as_str().unwrap_or_default().to_string(),
    }))
}

async fn upload_thumb(s: &Session, url: &str) -> Option<Value> {
    let mut r = Fetch::Url(Url::parse(url).ok()?).send().await.ok()?;
    let ct = r.headers().get("content-type").ok().flatten()?;
    if !ct.starts_with("image/") || r.status_code() >= 400 {
        return None;
    }
    let bytes = r.bytes().await.ok()?;
    if bytes.len() > 950_000 {
        return None;
    }
    let body: JsValue = Uint8Array::from(bytes.as_slice()).into();
    let res = send(&format!("{}/xrpc/com.atproto.repo.uploadBlob", s.service), Some(&s.jwt), &ct, body)
        .await
        .ok()?;
    Some(res["blob"].clone())
}

/// Posts the link as an external embed. Returns the record URI.
pub async fn post(env: &Env, l: &Link) -> Result<Option<String>> {
    let Some(s) = login(env).await? else { return Ok(None) };

    let mut text = truncate(&l.display_title(), 220);
    let mut facets = Vec::new();
    let tags = l.tag_list();
    if !tags.is_empty() {
        text.push_str("\n\n");
    }
    for (n, t) in tags.iter().enumerate() {
        if n > 0 {
            text.push(' ');
        }
        let start = text.len();
        text.push('#');
        text.push_str(t);
        if text.chars().count() > 300 {
            text.truncate(start);
            break;
        }
        facets.push(json!({
            "index": { "byteStart": start, "byteEnd": text.len() },
            "features": [{ "$type": "app.bsky.richtext.facet#tag", "tag": t }]
        }));
    }

    let mut external = json!({
        "uri": l.url,
        "title": l.display_title(),
        "description": l.description.clone().unwrap_or_default(),
    });
    if let Some(img) = l.image.as_deref().filter(|i| !i.is_empty()) {
        if let Some(blob) = upload_thumb(&s, img).await {
            external["thumb"] = blob;
        }
    }

    let res = xrpc(
        &s,
        "com.atproto.repo.createRecord",
        &json!({
            "repo": s.did,
            "collection": "app.bsky.feed.post",
            "record": {
                "$type": "app.bsky.feed.post",
                "text": text.trim_end(),
                "createdAt": now_iso(),
                "facets": facets,
                "embed": { "$type": "app.bsky.embed.external", "external": external }
            }
        }),
    )
    .await?;
    Ok(res["uri"].as_str().map(String::from))
}

pub async fn delete(env: &Env, uri: &str) -> Result<()> {
    let Some(s) = login(env).await? else { return Ok(()) };
    let rkey = uri.rsplit('/').next().unwrap_or_default();
    xrpc(
        &s,
        "com.atproto.repo.deleteRecord",
        &json!({ "repo": s.did, "collection": "app.bsky.feed.post", "rkey": rkey }),
    )
    .await?;
    Ok(())
}
