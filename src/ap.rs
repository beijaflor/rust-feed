//! ActivityPub: WebFinger, actor, outbox, inbox (Follow/Undo), delivery.

use crate::{db, sig, util::*, Cfg};
use futures::future::join_all;
use serde_json::{json, Value};
use worker::*;

const PUBLIC: &str = "https://www.w3.org/ns/activitystreams#Public";

fn context() -> Value {
    json!([
        "https://www.w3.org/ns/activitystreams",
        "https://w3id.org/security/v1",
        {
            "manuallyApprovesFollowers": "as:manuallyApprovesFollowers",
            "toot": "http://joinmastodon.org/ns#",
            "discoverable": "toot:discoverable",
            "indexable": "toot:indexable",
            "schema": "http://schema.org#",
            "PropertyValue": "schema:PropertyValue",
            "value": "schema:value",
            "Hashtag": "as:Hashtag"
        }
    ])
}

pub fn webfinger(url: &Url, cfg: &Cfg) -> Result<Response> {
    let res = url
        .query_pairs()
        .find(|(k, _)| k == "resource")
        .map(|(_, v)| v.to_string())
        .unwrap_or_default();
    let acct = format!("acct:{}@{}", cfg.username, cfg.domain);
    if !res.eq_ignore_ascii_case(&acct) && res != cfg.actor_id() && res != cfg.url("") {
        return Response::error("Not found", 404);
    }
    let body = json!({
        "subject": acct,
        "aliases": [cfg.actor_id(), cfg.url("")],
        "links": [
            { "rel": "self", "type": "application/activity+json", "href": cfg.actor_id() },
            { "rel": "http://webfinger.net/rel/profile-page", "type": "text/html", "href": cfg.url("") }
        ]
    });
    let mut r = typed(body.to_string(), "application/jrd+json; charset=utf-8")?;
    r.headers_mut().set("access-control-allow-origin", "*")?;
    Ok(r)
}

pub fn actor(env: &Env, cfg: &Cfg) -> Result<Response> {
    let pem = env.secret("PUBLIC_KEY_PEM")?.to_string().replace("\\n", "\n");
    ap_json(&json!({
        "@context": context(),
        "id": cfg.actor_id(),
        "type": "Person",
        "preferredUsername": cfg.username,
        "name": cfg.display_name,
        "summary": format!("<p>{}</p>", esc(&cfg.summary)),
        "url": cfg.url(""),
        "inbox": cfg.url("/inbox"),
        "outbox": cfg.url("/outbox"),
        "followers": cfg.url("/followers"),
        "following": cfg.url("/following"),
        "endpoints": { "sharedInbox": cfg.url("/inbox") },
        "manuallyApprovesFollowers": false,
        "discoverable": true,
        "indexable": true,
        "icon": { "type": "Image", "mediaType": "image/png", "url": cfg.url("/avatar.png") },
        "attachment": [{
            "type": "PropertyValue", "name": "Web",
            "value": format!("<a href=\"{0}\" rel=\"me\">{0}</a>", cfg.url(""))
        }],
        "publicKey": { "id": cfg.key_id(), "owner": cfg.actor_id(), "publicKeyPem": pem.trim() }
    }))
}

pub fn note(cfg: &Cfg, l: &db::Link) -> Value {
    let tags = l.tag_list();
    let tag_url = |t: &str| cfg.url(&format!("/tags/{t}"));
    let mut content = format!(
        "<p>{}</p><p><a href=\"{u}\" rel=\"nofollow noopener noreferrer\" target=\"_blank\">{u}</a></p>",
        esc(&l.display_title()),
        u = esc(&l.url)
    );
    if !tags.is_empty() {
        let chips: Vec<String> = tags
            .iter()
            .map(|t| {
                format!(
                    "<a href=\"{}\" class=\"mention hashtag\" rel=\"tag\">#<span>{}</span></a>",
                    esc(&tag_url(t)),
                    esc(t)
                )
            })
            .collect();
        content.push_str(&format!("<p>{}</p>", chips.join(" ")));
    }
    json!({
        "id": cfg.link_url(&l.id),
        "type": "Note",
        "attributedTo": cfg.actor_id(),
        "content": content,
        "url": cfg.link_url(&l.id),
        "published": l.created_at,
        "to": [PUBLIC],
        "cc": [cfg.url("/followers")],
        "sensitive": false,
        "tag": tags.iter().map(|t| json!({ "type": "Hashtag", "name": format!("#{t}"), "href": tag_url(t) })).collect::<Vec<_>>()
    })
}

pub fn create_activity(cfg: &Cfg, l: &db::Link) -> Value {
    json!({
        "@context": context(),
        "id": format!("{}/activity", cfg.link_url(&l.id)),
        "type": "Create",
        "actor": cfg.actor_id(),
        "published": l.created_at,
        "to": [PUBLIC],
        "cc": [cfg.url("/followers")],
        "object": note(cfg, l)
    })
}

pub fn delete_activity(cfg: &Cfg, id: &str) -> Value {
    json!({
        "@context": context(),
        "id": format!("{}#delete", cfg.link_url(id)),
        "type": "Delete",
        "actor": cfg.actor_id(),
        "to": [PUBLIC],
        "cc": [cfg.url("/followers")],
        "object": { "id": cfg.link_url(id), "type": "Tombstone" }
    })
}

pub async fn note_response(env: &Env, cfg: &Cfg, id: &str) -> Result<Response> {
    match db::get(&env.d1("DB")?, id).await? {
        Some(l) => {
            let mut n = note(cfg, &l);
            n["@context"] = context();
            ap_json(&n)
        }
        None => Response::error("Gone", 410),
    }
}

pub async fn create_response(env: &Env, cfg: &Cfg, id: &str) -> Result<Response> {
    match db::get(&env.d1("DB")?, id).await? {
        Some(l) => ap_json(&create_activity(cfg, &l)),
        None => Response::error("Gone", 410),
    }
}

pub async fn outbox(env: &Env, cfg: &Cfg, url: &Url) -> Result<Response> {
    let db = env.d1("DB")?;
    let is_page = url.query_pairs().any(|(k, v)| k == "page" && v == "true");
    if is_page {
        let links = db::list(&db, None, 20).await?;
        ap_json(&json!({
            "@context": context(),
            "id": cfg.url("/outbox?page=true"),
            "type": "OrderedCollectionPage",
            "partOf": cfg.url("/outbox"),
            "orderedItems": links.iter().map(|l| create_activity(cfg, l)).collect::<Vec<_>>()
        }))
    } else {
        let total = db::count(&db, "links").await?;
        ap_json(&json!({
            "@context": context(),
            "id": cfg.url("/outbox"),
            "type": "OrderedCollection",
            "totalItems": total,
            "first": cfg.url("/outbox?page=true")
        }))
    }
}

pub fn following(cfg: &Cfg) -> Result<Response> {
    ap_json(&json!({
        "@context": context(),
        "id": cfg.url("/following"),
        "type": "OrderedCollection",
        "totalItems": 0
    }))
}

pub async fn followers(env: &Env, cfg: &Cfg) -> Result<Response> {
    let total = db::count(&env.d1("DB")?, "followers").await?;
    // Count only; follower identities are not published.
    ap_json(&json!({
        "@context": context(),
        "id": cfg.url("/followers"),
        "type": "OrderedCollection",
        "totalItems": total
    }))
}

pub async fn inbox(mut req: Request, env: &Env, ctx: &Context, cfg: &Cfg) -> Result<Response> {
    let body = req.bytes().await?;
    let headers = req.headers().clone();
    let path = req.path();
    let v: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return Response::error("Bad JSON", 400),
    };
    let typ = v["type"].as_str().unwrap_or_default();
    let actor = v["actor"].as_str().unwrap_or_default().to_string();

    let signer = match sig::verify(env, cfg, &headers, &path, &body).await {
        Ok(s) => s,
        Err(e) => {
            // Account deletions can arrive after the remote key is removed.
            // Confirm the actor is actually gone (404/410) before removing the follower.
            if typ == "Delete" && !actor.is_empty() && v["object"].as_str() == Some(actor.as_str()) {
                match sig::signed_fetch(env, cfg, &actor, None).await {
                    Ok(r) if r.status_code() == 404 || r.status_code() == 410 => {
                        let _ = db::remove_follower(&env.d1("DB")?, &actor).await;
                        return Response::empty().map(|r| r.with_status(202));
                    }
                    _ => {}
                }
            }
            console_warn!("inbox: rejected signature: {e}");
            return Response::error("Unauthorized", 401);
        }
    };
    if signer != actor {
        return Response::error("Actor/key mismatch", 401);
    }

    let db = env.d1("DB")?;
    match typ {
        "Follow" if v["object"].as_str() == Some(cfg.actor_id().as_str()) => {
            let remote = sig::fetch_json(env, cfg, &actor).await?;
            let inbox = remote["inbox"].as_str().ok_or_else(|| rust_err("actor without inbox"))?;
            let shared = remote["endpoints"]["sharedInbox"].as_str();
            db::add_follower(&db, &actor, inbox, shared).await?;

            let accept = json!({
                "@context": context(),
                "id": format!("{}#accept-{}", cfg.actor_id(), new_id()),
                "type": "Accept",
                "actor": cfg.actor_id(),
                "object": v
            });
            let (env2, cfg2, inbox) = (env.clone(), cfg.clone(), inbox.to_string());
            ctx.wait_until(async move {
                if let Err(e) = sig::signed_fetch(&env2, &cfg2, &inbox, Some(&accept.to_string())).await {
                    console_error!("accept delivery failed: {e}");
                }
            });
        }
        "Undo" => {
            let obj = &v["object"];
            if obj.is_string() || obj["type"].as_str() == Some("Follow") {
                db::remove_follower(&db, &actor).await?;
            }
        }
        _ => {} // Likes, boosts, replies: ignored.
    }
    Response::empty().map(|r| r.with_status(202))
}

/// Fan out an activity to all follower inboxes in parallel.
pub async fn deliver(env: &Env, cfg: &Cfg, activity: Value) {
    let inboxes = match env.d1("DB") {
        Ok(db) => db::inboxes(&db).await.unwrap_or_default(),
        Err(_) => return,
    };
    let body = activity.to_string();
    let results = join_all(inboxes.iter().map(|i| sig::signed_fetch(env, cfg, i, Some(&body)))).await;
    for (inbox, r) in inboxes.iter().zip(results) {
        match r {
            Ok(r) if r.status_code() < 300 => {}
            Ok(r) => console_warn!("deliver {inbox}: HTTP {}", r.status_code()),
            Err(e) => console_warn!("deliver {inbox}: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cfg() -> Cfg {
        Cfg {
            domain: "beijaflow.dev".into(),
            base: "/feed/rust".into(),
            username: "rust".into(),
            display_name: "Rust Links".into(),
            summary: "Curated Rust links".into(),
            bsky_public: String::new(),
        }
    }

    #[test]
    fn note_and_create_exclude_private_memo() {
        let cfg = test_cfg();
        let link = db::Link {
            id: "abc123".into(),
            url: "https://www.rust-lang.org/".into(),
            title: Some("Rust <Lang>".into()),
            description: Some("Fast & reliable".into()),
            image: None,
            site_name: Some("rust-lang.org".into()),
            tags: " async embedded ".into(),
            created_at: "2026-12-24T00:00:00.000Z".into(),
            bsky_uri: None,
            memo: Some("TOP_SECRET_MEMO".into()),
        };
        let n = note(&cfg, &link);
        let c = create_activity(&cfg, &link);
        let n_str = n.to_string();
        let c_str = c.to_string();

        assert!(!n_str.contains("TOP_SECRET_MEMO"));
        assert!(!c_str.contains("TOP_SECRET_MEMO"));
        assert_eq!(n["type"], "Note");
        assert!(n["content"].as_str().unwrap().contains("Rust &lt;Lang&gt;"));
        assert!(n["content"].as_str().unwrap().contains(r#"href="https://www.rust-lang.org/""#));
        assert!(n["content"].as_str().unwrap().contains("#<span>async</span>"));
        assert_eq!(n["tag"].as_array().unwrap().len(), 2);
        assert_eq!(n["tag"][0]["type"], "Hashtag");
        assert_eq!(n["tag"][0]["name"], "#async");
        assert_eq!(c["type"], "Create");
        assert_eq!(c["object"]["id"], "https://beijaflow.dev/feed/rust/links/abc123");
    }

    #[test]
    fn delete_activity_uses_tombstone() {
        let cfg = test_cfg();
        let d = delete_activity(&cfg, "abc123");
        assert_eq!(d["type"], "Delete");
        assert_eq!(d["actor"], "https://beijaflow.dev/feed/rust/actor");
        assert_eq!(d["object"]["type"], "Tombstone");
        assert_eq!(d["object"]["id"], "https://beijaflow.dev/feed/rust/links/abc123");
    }
}
