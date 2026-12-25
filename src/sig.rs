//! HTTP Signatures (draft-cavage) as used across the fediverse.

use crate::{crypto, util::*, Cfg};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use worker::js_sys;
use worker::wasm_bindgen::JsValue;
use worker::*;

pub fn digest(body: &[u8]) -> String {
    format!("SHA-256={}", B64.encode(Sha256::digest(body)))
}

fn digest_matches(header_value: &str, body: &[u8]) -> bool {
    let expected = B64.encode(Sha256::digest(body));
    header_value.split(',').any(|part| {
        if let Some((alg, val)) = part.trim().split_once('=') {
            alg.trim().eq_ignore_ascii_case("sha-256") && val.trim() == expected
        } else {
            false
        }
    })
}

/// GET (body = None) or POST an ActivityPub document, signed with our actor key.
pub async fn signed_fetch(env: &Env, cfg: &Cfg, url: &str, body: Option<&str>) -> Result<Response> {
    let u = Url::parse(url).map_err(rust_err)?;
    let mut host = u.host_str().ok_or_else(|| rust_err("url without host"))?.to_string();
    if let Some(p) = u.port() {
        host = format!("{host}:{p}");
    }
    let mut target = u.path().to_string();
    if let Some(q) = u.query() {
        target.push('?');
        target.push_str(q);
    }
    let date = http_date();
    let method = if body.is_some() { "post" } else { "get" };

    let mut names = vec!["(request-target)", "host", "date"];
    let mut lines = vec![
        format!("(request-target): {method} {target}"),
        format!("host: {host}"),
        format!("date: {date}"),
    ];
    let headers = Headers::new();
    headers.set("date", &date)?;
    headers.set("accept", "application/activity+json, application/ld+json")?;
    headers.set("user-agent", &format!("rust-feed/0.1 (+{})", cfg.url("")))?;
    if let Some(b) = body {
        let d = digest(b.as_bytes());
        names.push("digest");
        lines.push(format!("digest: {d}"));
        headers.set("digest", &d)?;
        headers.set("content-type", "application/activity+json")?;
    }
    let pem = env.secret("PRIVATE_KEY_PEM")?.to_string().replace("\\n", "\n");
    let sig = crypto::sign(&pem, lines.join("\n").as_bytes()).await?;
    headers.set(
        "signature",
        &format!(
            r#"keyId="{}",algorithm="rsa-sha256",headers="{}",signature="{}""#,
            cfg.key_id(),
            names.join(" "),
            B64.encode(sig)
        ),
    )?;

    let mut init = RequestInit::new();
    init.with_method(if body.is_some() { Method::Post } else { Method::Get })
        .with_headers(headers);
    if let Some(b) = body {
        init.with_body(Some(JsValue::from_str(b)));
    }
    Fetch::Request(Request::new_with_init(url, &init)?).send().await
}

pub async fn fetch_json(env: &Env, cfg: &Cfg, url: &str) -> Result<Value> {
    let mut r = signed_fetch(env, cfg, url, None).await?;
    if r.status_code() >= 400 {
        return Err(rust_err(format!("GET {url} -> {}", r.status_code())));
    }
    serde_json::from_str(&r.text().await?).map_err(rust_err)
}

/// Verifies an incoming signed POST. Returns the actor that owns the key.
pub async fn verify(env: &Env, cfg: &Cfg, headers: &Headers, path: &str, body: &[u8]) -> Result<String> {
    let sig_h = headers.get("signature")?.ok_or_else(|| rust_err("missing Signature"))?;
    let params: HashMap<String, String> = sig_h
        .split(',')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().trim_matches('"').to_string()))
        .collect();
    let key_id = params.get("keyId").ok_or_else(|| rust_err("missing keyId"))?;
    let names = params.get("headers").map(String::as_str).unwrap_or("date");
    let sig = B64
        .decode(params.get("signature").ok_or_else(|| rust_err("missing signature"))?)
        .map_err(rust_err)?;

    match headers.get("digest")? {
        Some(d) if digest_matches(&d, body) => {}
        _ => return Err(rust_err("digest mismatch")),
    }
    if !names.split_whitespace().any(|n| n == "digest") {
        return Err(rust_err("digest not signed"));
    }

    if let Some(date_str) = headers.get("date")? {
        let ts = js_sys::Date::parse(&date_str);
        if ts.is_nan() || (js_sys::Date::now() - ts).abs() > 3_600_000.0 {
            return Err(rust_err("stale or invalid Date header"));
        }
    }

    let mut lines = Vec::new();
    for n in names.split_whitespace() {
        if n == "(request-target)" {
            lines.push(format!("(request-target): post {path}"));
        } else {
            let v = headers.get(n)?.ok_or_else(|| rust_err(format!("missing header {n}")))?;
            lines.push(format!("{n}: {v}"));
        }
    }

    let doc = fetch_json(env, cfg, key_id.split('#').next().unwrap_or(key_id)).await?;
    let pk = if doc["publicKey"].is_array() {
        &doc["publicKey"][0]
    } else if doc["publicKey"].is_object() {
        &doc["publicKey"]
    } else {
        &doc
    };
    let pem = pk["publicKeyPem"].as_str().ok_or_else(|| rust_err("no publicKeyPem"))?;
    let owner = pk["owner"]
        .as_str()
        .or(doc["owner"].as_str())
        .or(doc["id"].as_str())
        .ok_or_else(|| rust_err("no key owner"))?;

    if crypto::verify_spki(pem, lines.join("\n").as_bytes(), &sig).await? {
        Ok(owner.to_string())
    } else {
        Err(rust_err("bad signature"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_and_header_matching() {
        let body = b"hello activitypub";
        let d = digest(body);
        assert!(d.starts_with("SHA-256="));
        assert!(digest_matches(&d, body));
        assert!(digest_matches(&d.replacen("SHA-256", "sha-256", 1), body));
        let multi = format!("sha-512=AAAA, {}", d.replacen("SHA-256", "sha-256", 1));
        assert!(digest_matches(&multi, body));
        assert!(!digest_matches(&d, b"tampered"));
        assert!(!digest_matches("md5=AAAA", body));
    }
}
