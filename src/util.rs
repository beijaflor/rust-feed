use worker::js_sys;
use worker::*;

pub fn rust_err<E: std::fmt::Display>(e: E) -> Error {
    Error::RustError(e.to_string())
}

pub fn now_iso() -> String {
    String::from(js_sys::Date::new_0().to_iso_string())
}

pub fn iso_from_ms(ms: f64) -> String {
    String::from(js_sys::Date::new(&worker::wasm_bindgen::JsValue::from_f64(ms)).to_iso_string())
}

pub fn http_date() -> String {
    String::from(js_sys::Date::new_0().to_utc_string())
}

pub fn now_secs() -> f64 {
    js_sys::Date::now() / 1000.0
}

fn base36(mut n: u64) -> String {
    const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".into();
    }
    let mut v = Vec::new();
    while n > 0 {
        v.push(D[(n % 36) as usize]);
        n /= 36;
    }
    v.reverse();
    String::from_utf8(v).unwrap()
}

/// Time-sortable short id.
pub fn new_id() -> String {
    new_id_at(js_sys::Date::now() as u64)
}

pub fn new_id_at(ms: u64) -> String {
    let r = (js_sys::Math::random() * 46656.0) as u64;
    format!("{}{:0>3}", base36(ms), base36(r))
}

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n.saturating_sub(1)).collect();
        t = t.trim_end().to_string();
        t.push('…');
        t
    }
}

pub fn wants_ap(req: &Request) -> bool {
    req.headers()
        .get("accept")
        .ok()
        .flatten()
        .map(|a| a.contains("application/activity+json") || a.contains("application/ld+json"))
        .unwrap_or(false)
}

/// Normalises "Async, #embedded wasm" → ["async", "embedded", "wasm"].
pub fn parse_tags(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in s.split(|c: char| c == ',' || c.is_whitespace()) {
        let t: String = t
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_')
            .collect::<String>()
            .to_lowercase();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

pub fn typed(body: String, content_type: &str) -> Result<Response> {
    let mut r = Response::ok(body)?;
    r.headers_mut().set("content-type", content_type)?;
    Ok(r)
}

pub fn ap_json(v: &serde_json::Value) -> Result<Response> {
    let mut r = typed(v.to_string(), "application/activity+json; charset=utf-8")?;
    r.headers_mut().set("access-control-allow-origin", "*")?;
    Ok(r)
}

pub fn redirect(location: &str) -> Result<Response> {
    let mut r = Response::empty()?.with_status(303);
    r.headers_mut().set("location", location)?;
    Ok(r)
}

pub fn field(form: &FormData, k: &str) -> String {
    match form.get(k) {
        Some(FormEntry::Field(s)) => s.trim().to_string(),
        _ => String::new(),
    }
}

pub fn opt(s: String) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_normalizes_tags() {
        assert_eq!(
            parse_tags("Async, #embedded wasm async  Rust-lang!"),
            vec!["async", "embedded", "wasm", "rustlang"]
        );
        assert!(parse_tags(" , # ").is_empty());
    }

    #[test]
    fn escapes_html() {
        assert_eq!(
            esc(r#"<a href="x">&'y'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;y&#39;&lt;/a&gt;"
        );
    }

    #[test]
    fn truncates_on_char_boundary() {
        assert_eq!(truncate("hello", 10), "hello");
        assert_eq!(truncate("hello world", 7), "hello…");
        assert_eq!(truncate("あいうえお", 4), "あいう…");
    }
}
