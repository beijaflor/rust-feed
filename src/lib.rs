//! Rust Links — a single-actor ActivityPub link feed on Cloudflare Workers.

use worker::*;

mod access;
mod ap;
mod api;
mod bsky;
mod crypto;
mod db;
mod html;
mod ogp;
mod sig;
mod util;

use util::*;

#[derive(Clone)]
pub struct Cfg {
    pub domain: String,
    pub base: String,
    pub username: String,
    pub display_name: String,
    pub summary: String,
    pub bsky_public: String,
}

impl Cfg {
    fn from_env(env: &Env) -> Result<Self> {
        let v = |k: &str| env.var(k).map(|v| v.to_string()).unwrap_or_default();
        Ok(Self {
            domain: v("DOMAIN"),
            base: v("BASE_PATH").trim_end_matches('/').to_string(),
            username: v("USERNAME"),
            display_name: v("DISPLAY_NAME"),
            summary: v("SUMMARY"),
            bsky_public: v("BSKY_PUBLIC_HANDLE"),
        })
    }
    /// Root-relative path under the feed base path (for browser links and redirects).
    pub fn path(&self, p: &str) -> String {
        if self.base.is_empty() && p.is_empty() {
            "/".to_string()
        } else {
            format!("{}{}", self.base, p)
        }
    }
    /// Absolute URL under the feed base path.
    pub fn url(&self, p: &str) -> String {
        format!("https://{}{}{}", self.domain, self.base, p)
    }
    pub fn actor_id(&self) -> String {
        self.url("/actor")
    }
    pub fn key_id(&self) -> String {
        format!("{}#main-key", self.actor_id())
    }
    pub fn link_url(&self, id: &str) -> String {
        self.url(&format!("/links/{id}"))
    }
    pub fn handle(&self) -> String {
        format!("@{}@{}", self.username, self.domain)
    }
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, ctx: Context) -> Result<Response> {
    let cfg = Cfg::from_env(&env)?;
    match route(req, &env, &ctx, &cfg).await {
        Ok(r) => Ok(r),
        Err(e) => {
            console_error!("error: {e}");
            Response::error("Internal error", 500)
        }
    }
}

async fn route(mut req: Request, env: &Env, ctx: &Context, cfg: &Cfg) -> Result<Response> {
    let url = req.url()?;
    let path = url.path().to_string();

    if path == "/.well-known/webfinger" {
        return ap::webfinger(&url, cfg);
    }
    let Some(rest) = path.strip_prefix(&cfg.base) else {
        return Response::error("Not found", 404);
    };
    if !(rest.is_empty() || rest.starts_with('/')) {
        return Response::error("Not found", 404);
    }
    let segs: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    let is_ap = wants_ap(&req);
    let method = req.method();

    match (method, segs.as_slice()) {
        (Method::Get, []) | (Method::Get, ["actor"]) if is_ap => ap::actor(env, cfg),
        (Method::Get, []) => html::index(env, cfg, None, &url).await,
        (Method::Get, ["actor"]) => redirect(&cfg.path("")),
        (Method::Get, ["style.css"]) => html::css(),
        (Method::Get, ["avatar.png"]) => html::avatar(),
        (Method::Get, ["feed.atom"]) => html::atom(env, cfg).await,
        (Method::Get, ["outbox"]) => ap::outbox(env, cfg, &url).await,
        (Method::Get, ["followers"]) => ap::followers(env, cfg).await,
        (Method::Get, ["following"]) => ap::following(cfg),
        (Method::Post, ["inbox"]) => ap::inbox(req, env, ctx, cfg).await,
        (Method::Get, ["tags", tag]) => html::index(env, cfg, Some(tag), &url).await,
        (Method::Get, ["links", id]) if is_ap => ap::note_response(env, cfg, id).await,
        (Method::Get, ["links", id]) => html::link_page(env, cfg, id).await,
        (Method::Get, ["links", id, "activity"]) => ap::create_response(env, cfg, id).await,
        (m, ["admin", tail @ ..]) => {
            if !access::is_admin(&req, env).await.unwrap_or(false) {
                return Response::error("Forbidden — sign in through Cloudflare Access", 403);
            }
            admin(&mut req, m, tail, env, ctx, cfg, &url).await
        }
        _ => Response::error("Not found", 404),
    }
}

async fn admin(
    req: &mut Request,
    method: Method,
    tail: &[&str],
    env: &Env,
    ctx: &Context,
    cfg: &Cfg,
    url: &Url,
) -> Result<Response> {
    let db = env.d1("DB")?;
    match (method, tail) {
        (Method::Get, []) => html::admin(env, cfg, url).await,
        (Method::Get, ["api", "links"]) => api::list(&db, cfg).await,
        (Method::Post, ["api", "links"]) => api::submit(req, &db, env, ctx, cfg).await,
        (Method::Delete, ["api", "links", id]) => api::delete(&db, env, ctx, cfg, id).await,
        (Method::Post, ["preview"]) => {
            let form = req.form_data().await?;
            let url = field(&form, "url");
            match Url::parse(&url) {
                Ok(u) if u.scheme() == "http" || u.scheme() == "https" => {}
                _ => return Response::error("Invalid URL (only http/https supported)", 400),
            }
            let card = ogp::fetch(&url).await?;
            html::admin_preview(cfg, &card)
        }
        (Method::Post, ["publish"]) => {
            let form = req.form_data().await?;
            let url = field(&form, "url");
            if Url::parse(&url).is_err() {
                return Response::error("Invalid URL", 400);
            }
            let tags = parse_tags(&field(&form, "tags"));
            let link = db::Link {
                id: new_id(),
                url,
                title: opt(field(&form, "title")),
                description: opt(field(&form, "description")),
                image: opt(field(&form, "image")),
                site_name: opt(field(&form, "site_name")),
                tags: if tags.is_empty() { String::new() } else { format!(" {} ", tags.join(" ")) },
                created_at: now_iso(),
                bsky_uri: None,
                memo: None,
            };
            db::insert(&db, &link).await?;
            db::set_memo(&db, &link.id, &field(&form, "memo")).await?;

            let (env2, cfg2, link2) = (env.clone(), cfg.clone(), link.clone());
            let crosspost = field(&form, "bsky") == "on";
            ctx.wait_until(async move {
                ap::deliver(&env2, &cfg2, ap::create_activity(&cfg2, &link2)).await;
                if crosspost {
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
            redirect(&cfg.path("/admin"))
        }
        (Method::Post, ["links", id, "memo"]) => {
            let form = req.form_data().await?;
            db::set_memo(&db, id, &field(&form, "memo")).await?;
            redirect(&format!("{}#l-{id}", cfg.path("/admin")))
        }
        (Method::Post, ["links", id, "delete"]) => {
            if let Some(link) = db::get(&db, id).await? {
                db::delete(&db, id).await?;
                let (env2, cfg2) = (env.clone(), cfg.clone());
                ctx.wait_until(async move {
                    ap::deliver(&env2, &cfg2, ap::delete_activity(&cfg2, &link.id)).await;
                    if let Some(uri) = link.bsky_uri {
                        if let Err(e) = bsky::delete(&env2, &uri).await {
                            console_error!("bluesky delete: {e}");
                        }
                    }
                });
            }
            redirect(&cfg.path("/admin"))
        }
        _ => Response::error("Not found", 404),
    }
}
