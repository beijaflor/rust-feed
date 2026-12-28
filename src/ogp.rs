//! Minimal OpenGraph / Twitter card extraction without an HTML parser dependency.

use crate::util::rust_err;
use futures::StreamExt;
use std::collections::HashMap;
use worker::*;

const MAX_CONTENT_LENGTH: usize = 2_000_000;
const MAX_READ_BYTES: usize = 262_144;

#[derive(Debug, Default, Clone)]
pub struct Card {
    pub url: String,
    pub title: String,
    pub description: String,
    pub image: String,
    pub site_name: String,
}

pub async fn fetch(url: &str) -> Result<Card> {
    let u = Url::parse(url).map_err(rust_err)?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return Err(rust_err("only http(s) URLs"));
    }
    let h = Headers::new();
    h.set("user-agent", "Mozilla/5.0 (compatible; rust-feed/0.1; +https://beijaflor.dev/feed/rust)")?;
    h.set("accept", "text/html,application/xhtml+xml")?;
    let mut init = RequestInit::new();
    init.with_headers(h);
    let html = match Fetch::Request(Request::new_with_init(url, &init)?).send().await {
        Ok(mut r) if r.status_code() < 400 => {
            let is_html = r
                .headers()
                .get("content-type")
                .ok()
                .flatten()
                .map(|ct| {
                    let ct = ct.to_ascii_lowercase();
                    ct.contains("html") || ct.contains("xml")
                })
                .unwrap_or(true);
            let too_large = r
                .headers()
                .get("content-length")
                .ok()
                .flatten()
                .and_then(|v| v.trim().parse::<usize>().ok())
                .map(|len| len > MAX_CONTENT_LENGTH)
                .unwrap_or(false);
            if !is_html || too_large {
                String::new()
            } else if let Ok(mut stream) = r.stream() {
                let mut buf = Vec::with_capacity(MAX_READ_BYTES.min(32_768));
                while let Some(chunk) = stream.next().await {
                    match chunk {
                        Ok(bytes) => {
                            let rem = MAX_READ_BYTES.saturating_sub(buf.len());
                            if rem == 0 {
                                break;
                            }
                            buf.extend_from_slice(&bytes[..bytes.len().min(rem)]);
                            if buf.len() >= MAX_READ_BYTES {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                String::from_utf8_lossy(&buf).into_owned()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    };
    Ok(parse(&html, &u))
}

pub fn parse(html: &str, base: &Url) -> Card {
    let lower = html.to_ascii_lowercase();
    let end = lower.find("</head>").unwrap_or(lower.len());
    let mut m: HashMap<String, String> = HashMap::new();

    let mut i = 0;
    while i < end {
        let Some(p) = lower[i..end].find("<meta") else { break };
        let s = i + p;
        let Some(e) = lower[s..].find('>').map(|x| s + x) else { break };
        if s + 5 <= e {
            let attrs = parse_attrs(&html[s + 5..e]);
            let key = attrs.get("property").or_else(|| attrs.get("name"));
            if let (Some(k), Some(c)) = (key, attrs.get("content")) {
                m.entry(k.to_ascii_lowercase()).or_insert_with(|| decode(c).trim().to_string());
            }
        }
        i = e + 1;
    }

    let pick = |keys: &[&str]| keys.iter().find_map(|k| m.get(*k).filter(|v| !v.is_empty()).cloned());
    let title = pick(&["og:title", "twitter:title"]).unwrap_or_else(|| {
        lower
            .find("<title")
            .and_then(|s| lower[s..].find('>').map(|x| s + x + 1))
            .and_then(|s| lower[s..].find("</title>").map(|x| decode(&html[s..s + x]).trim().to_string()))
            .unwrap_or_default()
    });
    let image = pick(&["og:image", "og:image:url", "twitter:image", "twitter:image:src"])
        .and_then(|i| base.join(&i).ok())
        .map(|u| u.to_string())
        .unwrap_or_default();
    let site_name = pick(&["og:site_name"]).unwrap_or_else(|| {
        base.host_str().unwrap_or_default().trim_start_matches("www.").to_string()
    });

    Card {
        url: base.to_string(),
        title,
        description: pick(&["og:description", "twitter:description", "description"]).unwrap_or_default(),
        image,
        site_name,
    }
}

fn parse_attrs(s: &str) -> HashMap<String, String> {
    let b = s.as_bytes();
    let mut m = HashMap::new();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let ns = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        if ns == i {
            i += 1;
            continue;
        }
        let name = s[ns..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let val = if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                let vs = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                let v = &s[vs..i];
                i += 1;
                v
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                &s[vs..i]
            };
            m.insert(name, val.to_string());
        } else {
            m.insert(name, String::new());
        }
    }
    m
}

/// Decodes the handful of entities that show up in meta tags.
fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let Some(semi) = rest.find(';').filter(|&pos| pos < 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..semi];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_og() {
        let html = r#"<html><head><title>Fallback</title>
            <meta property="og:title" content="Rust 2027 &amp; beyond">
            <meta name=description content='A blog post'>
            <meta property="og:image" content="/img/card.png" />
            </head><body><meta property="og:title" content="ignored"></body></html>"#;
        let c = parse(html, &Url::parse("https://www.blog.rust-lang.org/post").unwrap());
        assert_eq!(c.title, "Rust 2027 & beyond");
        assert_eq!(c.description, "A blog post");
        assert_eq!(c.image, "https://www.blog.rust-lang.org/img/card.png");
        assert_eq!(c.site_name, "blog.rust-lang.org");
    }

    #[test]
    fn title_fallback_and_numeric_entities() {
        let html = "<head><title>It&#39;s &#x2014; ok</title></head>";
        let c = parse(html, &Url::parse("https://x.dev/").unwrap());
        assert_eq!(c.title, "It's — ok");
    }

    #[test]
    fn decodes_ampersand_before_multibyte_utf8() {
        let html = r#"<head><meta property="og:title" content="Rust &amp; 日本語 & 文字列入門"></head>"#;
        let c = parse(html, &Url::parse("https://x.dev/").unwrap());
        assert_eq!(c.title, "Rust & 日本語 & 文字列入門");

        let malformed = r#"<head><meta property="og:title" content="ok"</head><body>></body>"#;
        let _ = parse(malformed, &Url::parse("https://x.dev/").unwrap());
    }
}
