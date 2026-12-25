//! RSASSA-PKCS1-v1_5 / SHA-256 via the runtime's native WebCrypto.
//! Native crypto keeps us well inside the free plan's CPU budget.

use crate::util::rust_err;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use worker::js_sys::{self, Array, Function, Object, Promise, Reflect, Uint8Array};
use worker::wasm_bindgen::{JsCast, JsValue};
use worker::wasm_bindgen_futures::JsFuture;
use worker::Result;

fn subtle() -> Result<JsValue> {
    let c = Reflect::get(&js_sys::global(), &"crypto".into())?;
    Ok(Reflect::get(&c, &"subtle".into())?)
}

async fn call(method: &str, args: Array) -> Result<JsValue> {
    let s = subtle()?;
    let f: Function = Reflect::get(&s, &method.into())?.dyn_into()?;
    let p: Promise = f.apply(&s, &args)?.dyn_into()?;
    Ok(JsFuture::from(p).await?)
}

fn alg() -> Result<JsValue> {
    let o = Object::new();
    Reflect::set(&o, &"name".into(), &"RSASSA-PKCS1-v1_5".into())?;
    Reflect::set(&o, &"hash".into(), &"SHA-256".into())?;
    Ok(o.into())
}

fn bytes(b: &[u8]) -> JsValue {
    Uint8Array::from(b).into()
}

pub fn pem_to_der(pem: &str) -> Result<Vec<u8>> {
    let normalized = pem.replace("\\n", "\n");
    let b64: String = normalized
        .lines()
        .filter(|l| !l.trim().starts_with("-----"))
        .map(str::trim)
        .collect();
    B64.decode(b64).map_err(rust_err)
}

async fn import(format: &str, data: JsValue, usage: &str) -> Result<JsValue> {
    call(
        "importKey",
        Array::of5(&format.into(), &data, &alg()?, &false.into(), &Array::of1(&usage.into())),
    )
    .await
}

pub async fn sign(pkcs8_pem: &str, data: &[u8]) -> Result<Vec<u8>> {
    let key = import("pkcs8", bytes(&pem_to_der(pkcs8_pem)?), "sign").await?;
    let sig = call("sign", Array::of3(&alg()?, &key, &bytes(data))).await?;
    Ok(Uint8Array::new(&sig).to_vec())
}

async fn verify_with(key: JsValue, data: &[u8], sig: &[u8]) -> Result<bool> {
    let ok = call("verify", Array::of4(&alg()?, &key, &bytes(sig), &bytes(data))).await?;
    Ok(ok.as_bool().unwrap_or(false))
}

pub async fn verify_spki(spki_pem: &str, data: &[u8], sig: &[u8]) -> Result<bool> {
    let key = import("spki", bytes(&pem_to_der(spki_pem)?), "verify").await?;
    verify_with(key, data, sig).await
}

pub async fn verify_jwk(jwk: &serde_json::Value, data: &[u8], sig: &[u8]) -> Result<bool> {
    let obj = js_sys::JSON::parse(&jwk.to_string())?;
    let key = import("jwk", obj, "verify").await?;
    verify_with(key, data, sig).await
}
