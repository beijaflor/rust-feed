//! JSON admin API protected by Cloudflare Access (human login or Service Token).

use crate::{ap, bsky, db, ogp, util::*, Cfg};
use serde::Deserialize;
use serde_json::{json, Value};
use worker::*;

const MAX_BATCH: usize = 20;

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum TagsInput {
    List(Vec<String>),
    Text(String),
}

impl TagsInput {
    fn normalize(self) -> String {
        let joined = match self {
            TagsInput::List(v) => v.join(" "),
            TagsInput::Text(s) => s,
        };
        let tags = parse_tags(&joined);
        if tags.is_empty() {
            String::new()
        } else {
            format!(" {} ", tags.join(" "))
        }
    }
}

#[derive(Debug, Deserialize)]
struct LinkInput {
    url: String,
    title: Option<String>,
    fallback_title: Option<String>,
    description: Option<String>,
    image: Option<String>,
    site_name: Option<String>,
    tags: Option<TagsInput>,
    memo: Option<String>,
    fetch_ogp: Option<bool>,
    federate: Option<bool>,
    bsky: Option<bool>,
    skip_existing: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum SubmitPayload {
    Batch {
        links: Vec<LinkInput>,
        fetch_ogp: Option<bool>,
        federate: Option<bool>,
        bsky: Option<bool>,
        skip_existing: Option<bool>,
    },
    Single(LinkInput),
}

#[derive(Debug, Default)]
struct ResolvedFlags {
    fetch_ogp: bool,
    skip_existing: bool,
    federate: bool,
    bsky: bool,
}

fn resolve_flags(
    item: &LinkInput,
    batch_fetch_ogp: Option<bool>,
    batch_skip_existing: Option<bool>,
    batch_federate: Option<bool>,
    batch_bsky: Option<bool>,
    is_batch: bool,
) -> ResolvedFlags {
    ResolvedFlags {
        fetch_ogp: item.fetch_ogp.or(batch_fetch_ogp).unwrap_or(true),
        skip_existing: item
            .skip_existing
            .or(batch_skip_existing)
            .unwrap_or(is_batch),
        federate: item.federate.or(batch_federate).unwrap_or(!is_batch),
        bsky: item.bsky.or(batch_bsky).unwrap_or(false),
    }
}

fn clean_opt(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|v| !v.is_empty()).map(String::from)
}

fn merge_fields(
    item: &LinkInput,
    card: &ogp::Card,
    default_site: &str,
) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let title = clean_opt(item.title.as_deref())
        .or_else(|| clean_opt(Some(card.title.as_str())))
        .or_else(|| clean_opt(item.fallback_title.as_deref()));
    let description = clean_opt(item.description.as_deref())
        .or_else(|| clean_opt(Some(card.description.as_str())));
    let image = clean_opt(item.image.as_deref())
        .or_else(|| clean_opt(Some(card.image.as_str())));
    let site_name = clean_opt(item.site_name.as_deref())
        .or_else(|| clean_opt(Some(card.site_name.as_str())))
        .or_else(|| clean_opt(Some(default_site)));
    (title, description, image, site_name)
}

fn json_resp(v: Value, status: u16) -> Result<Response> {
    let mut r = typed(v.to_string(), "application/json; charset=utf-8")?;
    r = r.with_status(status);
    Ok(r)
}

fn link_json(cfg: &Cfg, l: &db::Link) -> Value {
    json!({
        "id": l.id,
        "url": l.url,
        "permalink": cfg.link_url(&l.id),
        "title": l.title,
        "description": l.description,
        "image": l.image,
        "site_name": l.site_name,
        "tags": l.tag_list(),
        "memo": l.memo,
        "created_at": l.created_at,
        "bsky_uri": l.bsky_uri,
    })
}

pub async fn list(db: &D1Database, cfg: &Cfg) -> Result<Response> {
    let links = db::list_admin(db, 200).await?;
    let items: Vec<Value> = links.iter().map(|l| link_json(cfg, l)).collect();
    json_resp(json!({ "count": items.len(), "links": items }), 200)
}

pub async fn submit(
    req: &mut Request,
    db: &D1Database,
    env: &Env,
    ctx: &Context,
    cfg: &Cfg,
) -> Result<Response> {
    let body = req.text().await?;
    let payload: SubmitPayload = match serde_json::from_str(&body) {
        Ok(p) => p,
        Err(e) => return json_resp(json!({ "error": format!("invalid JSON: {e}") }), 400),
    };

    let (items, is_batch, b_fetch, b_skip, b_fed, b_bsky) = match payload {
        SubmitPayload::Batch {
            links,
            fetch_ogp,
            federate,
            bsky,
            skip_existing,
        } => {
            if links.is_empty() || links.len() > MAX_BATCH {
                return json_resp(
                    json!({ "error": format!("batch must contain 1..={MAX_BATCH} links") }),
                    400,
                );
            }
            (links, true, fetch_ogp, skip_existing, federate, bsky)
        }
        SubmitPayload::Single(item) => (vec![item], false, None, None, None, None),
    };

    let base_ms = worker::js_sys::Date::now() as u64;
    let mut results: Vec<Value> = Vec::with_capacity(items.len());
    let mut created_count = 0usize;
    let mut skipped_count = 0usize;
    let mut error_count = 0usize;

    for (i, item) in items.into_iter().enumerate() {
        let url_str = item.url.trim().to_string();
        let parsed = match Url::parse(&url_str) {
            Ok(u) if u.scheme() == "http" || u.scheme() == "https" => u,
            _ => {
                if !is_batch {
                    return json_resp(
                        json!({ "error": "invalid URL (only http/https supported)" }),
                        400,
                    );
                }
                error_count += 1;
                results.push(json!({
                    "url": url_str,
                    "status": "error",
                    "error": "invalid URL (only http/https supported)",
                }));
                continue;
            }
        };

        let flags = resolve_flags(&item, b_fetch, b_skip, b_fed, b_bsky, is_batch);

        if flags.skip_existing && db::exists_by_url(db, &url_str).await? {
            if !is_batch {
                return json_resp(json!({ "skipped": true, "url": url_str }), 200);
            }
            skipped_count += 1;
            results.push(json!({ "url": url_str, "status": "skipped" }));
            continue;
        }

        let needs_ogp = clean_opt(item.title.as_deref()).is_none()
            || clean_opt(item.description.as_deref()).is_none()
            || clean_opt(item.image.as_deref()).is_none()
            || clean_opt(item.site_name.as_deref()).is_none();
        let card = if flags.fetch_ogp && needs_ogp {
            ogp::fetch(&url_str).await.unwrap_or_default()
        } else {
            ogp::Card::default()
        };

        let default_site = parsed.host_str().unwrap_or_default().trim_start_matches("www.");
        let (title, description, image, site_name) = merge_fields(&item, &card, default_site);
        let tags = item.tags.map(TagsInput::normalize).unwrap_or_default();
        let memo = clean_opt(item.memo.as_deref());

        let ts_ms = base_ms.saturating_sub((i as u64) * 1000);
        let link = db::Link {
            id: new_id_at(ts_ms),
            url: url_str,
            title,
            description,
            image,
            site_name,
            tags,
            created_at: iso_from_ms(ts_ms as f64),
            bsky_uri: None,
            memo: memo.clone(),
        };

        db::insert(db, &link).await?;
        if let Some(m) = memo.as_deref() {
            db::set_memo(db, &link.id, m).await?;
        }

        if flags.federate || flags.bsky {
            let (env2, cfg2, link2) = (env.clone(), cfg.clone(), link.clone());
            let (do_fed, do_bsky) = (flags.federate, flags.bsky);
            ctx.wait_until(async move {
                if do_fed {
                    ap::deliver(&env2, &cfg2, ap::create_activity(&cfg2, &link2)).await;
                }
                if do_bsky {
                    match bsky::post(&env2, &link2).await {
                        Ok(Some(uri)) => {
                            if let Ok(db) = env2.d1("DB") {
                                let _ = db::set_bsky(&db, &link2.id, &uri).await;
                            }
                        }
                        Ok(None) => {}
                        Err(e) => console_error!("bluesky: {e}"),
                    }
                }
            });
        }

        if !is_batch {
            return json_resp(
                json!({
                    "created": true,
                    "link": link_json(cfg, &link),
                }),
                201,
            );
        }
        created_count += 1;
        results.push(json!({
            "url": link.url,
            "id": link.id,
            "status": "created",
            "title": link.title,
            "has_image": link.image.is_some(),
        }));
    }

    json_resp(
        json!({
            "created": created_count,
            "skipped": skipped_count,
            "errors": error_count,
            "results": results,
        }),
        200,
    )
}

pub async fn delete(
    db: &D1Database,
    env: &Env,
    ctx: &Context,
    cfg: &Cfg,
    id: &str,
) -> Result<Response> {
    let Some(link) = db::get(db, id).await? else {
        return json_resp(json!({ "error": "not found" }), 404);
    };
    db::delete(db, id).await?;
    let (env2, cfg2) = (env.clone(), cfg.clone());
    ctx.wait_until(async move {
        ap::deliver(&env2, &cfg2, ap::delete_activity(&cfg2, &link.id)).await;
        if let Some(uri) = link.bsky_uri {
            if let Err(e) = bsky::delete(&env2, &uri).await {
                console_error!("bluesky delete: {e}");
            }
        }
    });
    json_resp(json!({ "deleted": true, "id": id }), 200)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_single_with_list_and_string_tags() {
        let p1: SubmitPayload = serde_json::from_str(
            r##"{"url":"https://example.com","tags":["Async","#Wasm","async"],"memo":"hi"}"##,
        )
        .unwrap();
        match p1 {
            SubmitPayload::Single(item) => {
                assert_eq!(item.url, "https://example.com");
                assert_eq!(item.tags.unwrap().normalize(), " async wasm ");
                assert_eq!(item.memo.as_deref(), Some("hi"));
            }
            SubmitPayload::Batch { .. } => panic!("expected Single"),
        }

        let p2: SubmitPayload = serde_json::from_str(
            r#"{"url":"https://example.com","tags":"Rust-lang, CLI #build"}"#,
        )
        .unwrap();
        match p2 {
            SubmitPayload::Single(item) => {
                assert_eq!(item.tags.unwrap().normalize(), " rustlang cli build ");
            }
            SubmitPayload::Batch { .. } => panic!("expected Single"),
        }
    }

    #[test]
    fn deserializes_batch_and_resolves_flags() {
        let p: SubmitPayload = serde_json::from_str(
            r#"{
                "federate": false,
                "skip_existing": true,
                "links": [
                    {"url": "https://a.example"},
                    {"url": "https://b.example", "federate": true, "fetch_ogp": false}
                ]
            }"#,
        )
        .unwrap();
        match p {
            SubmitPayload::Batch {
                links,
                fetch_ogp,
                federate,
                bsky,
                skip_existing,
            } => {
                assert_eq!(links.len(), 2);
                let f0 = resolve_flags(&links[0], fetch_ogp, skip_existing, federate, bsky, true);
                assert!(f0.fetch_ogp);
                assert!(f0.skip_existing);
                assert!(!f0.federate);
                assert!(!f0.bsky);

                let f1 = resolve_flags(&links[1], fetch_ogp, skip_existing, federate, bsky, true);
                assert!(!f1.fetch_ogp);
                assert!(f1.skip_existing);
                assert!(f1.federate);
                assert!(!f1.bsky);
            }
            SubmitPayload::Single(_) => panic!("expected Batch"),
        }
    }

    #[test]
    fn merge_fields_prefers_explicit_then_ogp_then_fallback() {
        let card = ogp::Card {
            url: "https://example.com/a".into(),
            title: "OGP Title".into(),
            description: "OGP Desc".into(),
            image: "https://example.com/og.png".into(),
            site_name: "Example".into(),
        };

        let explicit = LinkInput {
            url: "https://example.com/a".into(),
            title: Some("  Custom Title  ".into()),
            fallback_title: Some("Fallback".into()),
            description: None,
            image: None,
            site_name: None,
            tags: None,
            memo: None,
            fetch_ogp: None,
            federate: None,
            bsky: None,
            skip_existing: None,
        };
        let (t, d, img, site) = merge_fields(&explicit, &card, "example.com");
        assert_eq!(t.as_deref(), Some("Custom Title"));
        assert_eq!(d.as_deref(), Some("OGP Desc"));
        assert_eq!(img.as_deref(), Some("https://example.com/og.png"));
        assert_eq!(site.as_deref(), Some("Example"));

        let empty_card = ogp::Card::default();
        let with_fallback = LinkInput {
            url: "https://example.com/b".into(),
            title: None,
            fallback_title: Some("Fallback Title".into()),
            description: None,
            image: None,
            site_name: None,
            tags: None,
            memo: None,
            fetch_ogp: None,
            federate: None,
            bsky: None,
            skip_existing: None,
        };
        let (t2, d2, img2, site2) = merge_fields(&with_fallback, &empty_card, "example.com");
        assert_eq!(t2.as_deref(), Some("Fallback Title"));
        assert!(d2.is_none());
        assert!(img2.is_none());
        assert_eq!(site2.as_deref(), Some("example.com"));
    }
}
