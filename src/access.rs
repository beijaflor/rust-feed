//! Admin gate: validates the Cloudflare Access JWT (don't trust headers blindly).

use crate::{crypto, util::*};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine};
use serde_json::Value;
use worker::*;

pub async fn is_admin(req: &Request, env: &Env) -> Result<bool> {
    let var = |k: &str| env.var(k).map(|v| v.to_string()).unwrap_or_default();
    if var("DEV_ADMIN") == "1" || env.secret("DEV_ADMIN").map(|v| v.to_string() == "1").unwrap_or(false) {
        return Ok(true); // local `wrangler dev` only (.dev.vars)
    }
    let Some(jwt) = req.headers().get("cf-access-jwt-assertion")? else { return Ok(false) };
    let parts: Vec<&str> = jwt.split('.').collect();
    if parts.len() != 3 {
        return Ok(false);
    }
    let dec = |s: &str| -> Result<Vec<u8>> { B64URL.decode(s.trim_end_matches('=')).map_err(rust_err) };
    let header: Value = serde_json::from_slice(&dec(parts[0])?).map_err(rust_err)?;
    let claims: Value = serde_json::from_slice(&dec(parts[1])?).map_err(rust_err)?;
    let sig = dec(parts[2])?;

    let team = var("ACCESS_TEAM_DOMAIN");
    let aud = var("ACCESS_AUD");
    if team.is_empty() || team.contains("REPLACE") || aud.is_empty() || aud.contains("REPLACE") {
        return Ok(false);
    }
    let mut certs_resp =
        Fetch::Url(Url::parse(&format!("https://{team}/cdn-cgi/access/certs")).map_err(rust_err)?)
            .send()
            .await?;
    if certs_resp.status_code() != 200 {
        return Ok(false);
    }
    let certs: Value = certs_resp.json().await?;
    let kid = header["kid"].as_str().unwrap_or_default();
    let Some(jwk) = certs["keys"].as_array().and_then(|ks| ks.iter().find(|k| k["kid"] == kid)) else {
        return Ok(false);
    };
    let signed = format!("{}.{}", parts[0], parts[1]);
    if !crypto::verify_jwk(jwk, signed.as_bytes(), &sig).await? {
        return Ok(false);
    }

    let aud_ok = match &claims["aud"] {
        Value::String(a) => *a == aud,
        Value::Array(a) => a.iter().any(|x| x == aud.as_str()),
        _ => false,
    };
    let exp_ok = claims["exp"].as_f64().map(|e| e > now_secs()).unwrap_or(false);
    let iss_ok = claims["iss"].as_str() == Some(format!("https://{team}").as_str());
    let is_service_token = claims["common_name"]
        .as_str()
        .map(|s| !s.is_empty())
        .unwrap_or(false)
        && claims["email"].is_null();
    let admin_email = var("ADMIN_EMAIL");
    let email_ok = admin_email.is_empty()
        || is_service_token
        || claims["email"]
            .as_str()
            .map(|e| e.eq_ignore_ascii_case(&admin_email))
            .unwrap_or(false);
    Ok(aud_ok && exp_ok && iss_ok && email_ok)
}
