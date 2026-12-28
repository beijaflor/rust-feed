//! Server-rendered pages, Atom feed and stylesheet.

use crate::{db, ogp::Card, util::*, Cfg};
use worker::*;

const CSS: &str = include_str!("style.css");
const AVATAR: &[u8] = include_bytes!("../assets/avatar.png");
const PUBLIC_PAGE_SIZE: u32 = 48;
const ADMIN_PAGE_SIZE: u32 = 50;

fn page_param(url: &Url) -> u32 {
    url.query_pairs()
        .find(|(k, _)| k == "page")
        .and_then(|(_, v)| v.parse::<u32>().ok())
        .filter(|&p| p >= 1)
        .unwrap_or(1)
}

fn pager(base_path: &str, page: u32, total_items: u32, page_size: u32) -> String {
    let total_pages = total_items.div_ceil(page_size).max(1);
    if total_pages <= 1 {
        return String::new();
    }
    let page = page.clamp(1, total_pages);
    let prev = if page > 1 {
        let href = if page == 2 {
            base_path.to_string()
        } else {
            format!("{base_path}?page={}", page - 1)
        };
        format!(r#"<a class="pager-btn" href="{}">← Newer</a>"#, esc(&href))
    } else {
        r#"<span class="pager-btn disabled" aria-disabled="true">← Newer</span>"#.to_string()
    };
    let next = if page < total_pages {
        let href = format!("{base_path}?page={}", page + 1);
        format!(r#"<a class="pager-btn" href="{}">Older →</a>"#, esc(&href))
    } else {
        r#"<span class="pager-btn disabled" aria-disabled="true">Older →</span>"#.to_string()
    };
    format!(
        r#"<nav class="pager" aria-label="Pagination">{prev}<span class="pager-info">Page {page} of {total_pages}</span>{next}</nav>"#
    )
}

const COPY_JS: &str = r#"<script>
document.querySelectorAll('[data-copy]').forEach(b=>b.addEventListener('click',async()=>{
  try{await navigator.clipboard.writeText(b.dataset.copy);b.classList.add('copied');
  setTimeout(()=>b.classList.remove('copied'),1400);}catch(e){}
}));
</script>"#;

pub fn css() -> Result<Response> {
    let mut r = typed(CSS.to_string(), "text/css; charset=utf-8")?;
    r.headers_mut().set("cache-control", "public, max-age=3600")?;
    Ok(r)
}

pub fn avatar() -> Result<Response> {
    let mut r = Response::from_bytes(AVATAR.to_vec())?;
    r.headers_mut().set("content-type", "image/png")?;
    r.headers_mut().set("cache-control", "public, max-age=86400")?;
    Ok(r)
}

fn layout(cfg: &Cfg, title: &str, desc: &str, head: &str, body: &str) -> String {
    format!(
        r##"<!doctype html>
<html lang="en"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{t}</title>
<meta name="description" content="{d}">
<meta name="theme-color" content="#120e0c">
<link rel="icon" href="{base}/avatar.png">
<link rel="preconnect" href="https://fonts.googleapis.com"><link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;800&family=JetBrains+Mono:wght@400;600&display=swap">
<link rel="stylesheet" href="{base}/style.css">
<link rel="alternate" type="application/atom+xml" title="{name}" href="{base}/feed.atom">
{head}
</head><body>
<div class="aurora" aria-hidden="true"></div>
{body}
<footer class="foot wrap"><span>🦀 {name}</span><span>Federated via ActivityPub · <a href="{base}/feed.atom">Atom</a></span></footer>
{js}
</body></html>"##,
        t = esc(title),
        d = esc(desc),
        name = esc(&cfg.display_name),
        base = esc(&cfg.path("")),
        js = COPY_JS,
    )
}

fn card(cfg: &Cfg, l: &db::Link, big: bool) -> String {
    let url = esc(&l.url);
    let thumb = match l.image.as_deref().filter(|s| !s.is_empty()) {
        Some(i) => format!(
            r#"<a class="thumb" href="{url}" target="_blank" rel="noopener" tabindex="-1"><img src="{}" alt="" loading="lazy" decoding="async" referrerpolicy="no-referrer"></a>"#,
            esc(i)
        ),
        None => r#"<div class="thumb thumb-empty" aria-hidden="true">🦀</div>"#.into(),
    };
    let desc = l
        .description
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|d| format!("<p class=\"desc\">{}</p>", esc(&truncate(d, if big { 600 } else { 200 }))))
        .unwrap_or_default();
    let tags: String = l
        .tag_list()
        .iter()
        .map(|t| format!(r#"<a class="tag" href="{}">#{}</a>"#, esc(&cfg.path(&format!("/tags/{t}"))), esc(t)))
        .collect();
    format!(
        r#"<article class="card{big}" id="l-{id}">
  {thumb}
  <div class="body">
    <div class="meta"><span class="site">{site}</span><time datetime="{ts}">{date}</time></div>
    <h2 class="title"><a href="{url}" target="_blank" rel="noopener">{title}</a></h2>
    {desc}
    <div class="row"><div class="tags">{tags}</div><a class="perma" href="{perma}" aria-label="Permalink">↗</a></div>
  </div>
</article>"#,
        big = if big { " card-big" } else { "" },
        id = esc(&l.id),
        site = esc(l.site_name.as_deref().unwrap_or("")),
        ts = esc(&l.created_at),
        date = esc(l.created_at.get(..10).unwrap_or("")),
        title = esc(&l.display_title()),
        perma = esc(&cfg.path(&format!("/links/{}", l.id))),
    )
}

fn hero(cfg: &Cfg, count: u32) -> String {
    let bsky = if cfg.bsky_public.is_empty() {
        String::new()
    } else {
        format!(
            r#"<a class="pill pill-bsky" id="bsky-link" href="https://bsky.app/profile/{h}" target="_blank" rel="noopener">🦋 Bluesky</a>"#,
            h = esc(&cfg.bsky_public)
        )
    };
    format!(
        r#"<header class="hero"><div class="wrap">
  <img class="avatar" src="{base}/avatar.png" alt="" width="88" height="88">
  <div>
    <span class="badge">{count} links · curated by hand</span>
    <h1><a href="{base}">{name}</a></h1>
    <p class="lead">{summary}</p>
    <div class="follow">
      <button class="handle" id="copy-handle" data-copy="{handle}" title="Copy handle">
        <span class="mono">{handle}</span><span class="hint">copy</span><span class="done">copied ✓</span>
      </button>
      {bsky}
      <a class="pill" id="atom-link" href="{base}/feed.atom">◉ Atom</a>
    </div>
    <p class="sub">Follow from Mastodon, Misskey, GoToSocial… paste the handle into your app's search.</p>
  </div>
</div></header>"#,
        base = esc(&cfg.path("")),
        name = esc(&cfg.display_name),
        summary = esc(&cfg.summary),
        handle = esc(&cfg.handle()),
    )
}

pub async fn index(env: &Env, cfg: &Cfg, tag: Option<&str>, url: &Url) -> Result<Response> {
    let db = env.d1("DB")?;
    let tag = tag
        .map(|t| parse_tags(t).into_iter().next().unwrap_or_default())
        .filter(|t| !t.is_empty());
    let total_all = db::count(&db, "links").await?;
    let filtered_total = match tag.as_deref() {
        Some(t) => db::count_tag(&db, t).await?,
        None => total_all,
    };
    let total_pages = filtered_total.div_ceil(PUBLIC_PAGE_SIZE).max(1);
    let page = page_param(url).min(total_pages);
    let offset = (page - 1) * PUBLIC_PAGE_SIZE;
    let links = db::list_page(&db, tag.as_deref(), PUBLIC_PAGE_SIZE, offset).await?;
    let heading = match &tag {
        Some(t) => format!(
            r#"<div class="filter">Showing <span class="tag tag-on">#{}</span> ({filtered_total}) <a href="{}">clear</a></div>"#,
            esc(t),
            esc(&cfg.path(""))
        ),
        None => String::new(),
    };
    let cards: String = if links.is_empty() {
        r#"<p class="empty">No links yet. Check back soon.</p>"#.into()
    } else {
        links.iter().map(|l| card(cfg, l, false)).collect()
    };
    let pager_base = match tag.as_deref() {
        Some(t) => cfg.path(&format!("/tags/{t}")),
        None => cfg.path(""),
    };
    let nav = pager(&pager_base, page, filtered_total, PUBLIC_PAGE_SIZE);
    let body = format!(
        r#"{}<main class="wrap">{heading}<div class="grid">{cards}</div>{nav}</main>"#,
        hero(cfg, total_all)
    );
    let head = format!(
        r#"<link rel="alternate" type="application/activity+json" href="{a}"><meta property="og:title" content="{n}"><meta property="og:description" content="{s}"><meta property="og:image" content="{i}"><meta name="fediverse:creator" content="{h}">"#,
        a = esc(&cfg.actor_id()),
        n = esc(&cfg.display_name),
        s = esc(&cfg.summary),
        i = esc(&cfg.url("/avatar.png")),
        h = esc(cfg.handle().trim_start_matches('@')),
    );
    let title = match &tag {
        Some(t) => format!("#{t} · {}", cfg.display_name),
        None => cfg.display_name.clone(),
    };
    Response::from_html(layout(cfg, &title, &cfg.summary, &head, &body))
}

pub async fn link_page(env: &Env, cfg: &Cfg, id: &str) -> Result<Response> {
    let Some(l) = db::get(&env.d1("DB")?, id).await? else {
        return Response::error("Not found", 404);
    };
    let twitter_card = if l.image.as_deref().filter(|s| !s.is_empty()).is_some() {
        "summary_large_image"
    } else {
        "summary"
    };
    let head = format!(
        r#"<link rel="alternate" type="application/activity+json" href="{p}">
<meta name="twitter:card" content="{twitter_card}">
<meta property="og:type" content="article"><meta property="og:url" content="{p}">
<meta property="og:title" content="{t}"><meta property="og:description" content="{d}">{img}"#,
        p = esc(&cfg.link_url(&l.id)),
        t = esc(&l.display_title()),
        d = esc(l.description.as_deref().unwrap_or("")),
        img = l
            .image
            .as_deref()
            .map(|i| format!(r#"<meta property="og:image" content="{}">"#, esc(i)))
            .unwrap_or_default(),
    );
    let body = format!(
        r#"<main class="wrap narrow"><a class="back" href="{}">← all links</a>{}<a class="cta" id="visit-link" href="{}" target="_blank" rel="noopener">Visit link →</a></main>"#,
        esc(&cfg.path("")),
        card(cfg, &l, true),
        esc(&l.url)
    );
    Response::from_html(layout(
        cfg,
        &format!("{} · {}", l.display_title(), cfg.display_name),
        l.description.as_deref().unwrap_or(&cfg.summary),
        &head,
        &body,
    ))
}

pub async fn atom(env: &Env, cfg: &Cfg) -> Result<Response> {
    let links = db::list(&env.d1("DB")?, None, 50).await?;
    let updated = links.first().map(|l| l.created_at.clone()).unwrap_or_else(now_iso);
    let entries: String = links
        .iter()
        .map(|l| {
            let cats: String =
                l.tag_list().iter().map(|t| format!(r#"<category term="{}"/>"#, esc(t))).collect();
            format!(
                r#"<entry><title>{t}</title><link href="{u}"/><link rel="related" href="{p}"/><id>{p}</id><updated>{c}</updated><published>{c}</published><summary>{d}</summary>{cats}</entry>"#,
                t = esc(&l.display_title()),
                u = esc(&l.url),
                p = esc(&cfg.link_url(&l.id)),
                c = esc(&l.created_at),
                d = esc(l.description.as_deref().unwrap_or("")),
            )
        })
        .collect();
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom"><title>{n}</title><subtitle>{s}</subtitle><id>{b}</id><link rel="self" href="{b}/feed.atom"/><link href="{b}"/><icon>{b}/avatar.png</icon><updated>{updated}</updated><author><name>{n}</name></author>{entries}</feed>"#,
        n = esc(&cfg.display_name),
        s = esc(&cfg.summary),
        b = esc(&cfg.url("")),
    );
    typed(xml, "application/atom+xml; charset=utf-8")
}

// ───────────── admin ─────────────

fn admin_shell(cfg: &Cfg, title: &str, inner: &str) -> Result<Response> {
    let body = format!(
        r#"<main class="wrap narrow admin"><nav class="adminnav"><a href="{b}/admin">Admin</a><a href="{b}">View public feed ↗</a></nav>{inner}</main>"#,
        b = esc(&cfg.path(""))
    );
    let mut r = Response::from_html(layout(cfg, title, "Admin", r#"<meta name="robots" content="noindex">"#, &body))?;
    r.headers_mut().set("cache-control", "private, no-store")?;
    Ok(r)
}

pub async fn admin(env: &Env, cfg: &Cfg, url: &Url) -> Result<Response> {
    let db = env.d1("DB")?;
    let total_links = db::count(&db, "links").await?;
    let total_pages = total_links.div_ceil(ADMIN_PAGE_SIZE).max(1);
    let page = page_param(url).min(total_pages);
    let offset = (page - 1) * ADMIN_PAGE_SIZE;
    let links = db::list_admin_page(&db, ADMIN_PAGE_SIZE, offset).await?;
    let followers = db::count(&db, "followers").await?;
    let items: String = links
        .iter()
        .map(|l| {
            format!(
                r#"<div class="adminitem">{card}
<form method="post" action="{b}/admin/links/{id}/memo" class="memo">
  <label for="memo-{id}">🔒 Private memo</label>
  <textarea id="memo-{id}" name="memo" rows="2" placeholder="Only you can see this.">{memo}</textarea>
  <div class="actions"><button type="submit" id="save-memo-{id}">Save memo</button></div>
</form>
<form method="post" action="{b}/admin/links/{id}/delete" onsubmit="return confirm('Delete this link everywhere (fediverse + Bluesky)?')">
  <button type="submit" class="danger" id="delete-{id}">Delete</button>{bsky}
</form></div>"#,
                card = card(cfg, l, false),
                b = esc(&cfg.path("")),
                id = esc(&l.id),
                memo = esc(l.memo.as_deref().unwrap_or("")),
                bsky = if l.bsky_uri.is_some() { r#" <span class="muted">· on Bluesky</span>"# } else { "" },
            )
        })
        .collect();
    let nav = pager(&cfg.path("/admin"), page, total_links, ADMIN_PAGE_SIZE);
    let inner = format!(
        r#"<h1>Add a link</h1>
<p class="muted">{followers} fediverse followers · {total_links} links</p>
<form method="post" action="{b}/admin/preview" class="add">
  <input type="url" name="url" id="add-url" required placeholder="https://…" autofocus>
  <button type="submit" id="fetch-card">Fetch card</button>
</form>
<div class="adminlist">{items}</div>{nav}"#,
        b = esc(&cfg.path("")),
    );
    admin_shell(cfg, "Admin", &inner)
}

pub fn admin_preview(cfg: &Cfg, c: &Card) -> Result<Response> {
    let img = if c.image.is_empty() {
        String::new()
    } else {
        format!(r#"<img class="preview-img" src="{}" alt="" referrerpolicy="no-referrer">"#, esc(&c.image))
    };
    let inner = format!(
        r#"<h1>Review card</h1>
<form method="post" action="{b}/admin/publish" class="publish">
  {img}
  <label>URL<input type="url" name="url" id="pub-url" value="{u}" required></label>
  <label>Title<input name="title" id="pub-title" value="{t}"></label>
  <label>Description<textarea name="description" id="pub-desc" rows="3">{d}</textarea></label>
  <div class="two">
    <label>Site<input name="site_name" id="pub-site" value="{s}"></label>
    <label>Image URL<input name="image" id="pub-image" value="{i}"></label>
  </div>
  <label>Tags <span class="muted">(become #hashtags)</span><input name="tags" id="pub-tags" placeholder="async, embedded, wasm"></label>
  <label>🔒 Private memo<textarea name="memo" id="pub-memo" rows="3" placeholder="Why this matters to you. Never published."></textarea></label>
  <label class="check"><input type="checkbox" name="bsky" id="pub-bsky" checked> Also post to Bluesky</label>
  <div class="actions"><a href="{b}/admin">Cancel</a><button type="submit" id="publish">Publish</button></div>
</form>"#,
        b = esc(&cfg.path("")),
        u = esc(&c.url),
        t = esc(&c.title),
        d = esc(&c.description),
        s = esc(&c.site_name),
        i = esc(&c.image),
    );
    admin_shell(cfg, "Review card", &inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_page_param() {
        assert_eq!(page_param(&Url::parse("https://x.dev/feed/rust").unwrap()), 1);
        assert_eq!(page_param(&Url::parse("https://x.dev/feed/rust?page=0").unwrap()), 1);
        assert_eq!(page_param(&Url::parse("https://x.dev/feed/rust?page=abc").unwrap()), 1);
        assert_eq!(page_param(&Url::parse("https://x.dev/feed/rust?page=3").unwrap()), 3);
    }

    #[test]
    fn renders_pager_states() {
        assert_eq!(pager("/feed/rust", 1, 48, 48), "");

        let p1 = pager("/feed/rust", 1, 120, 48);
        assert!(p1.contains("Page 1 of 3"));
        assert!(p1.contains(r#"<span class="pager-btn disabled" aria-disabled="true">← Newer</span>"#));
        assert!(p1.contains(r#"href="/feed/rust?page=2""#));

        let p2 = pager("/feed/rust", 2, 120, 48);
        assert!(p2.contains("Page 2 of 3"));
        assert!(p2.contains(r#"href="/feed/rust">← Newer</a>"#));
        assert!(p2.contains(r#"href="/feed/rust?page=3""#));

        let p3 = pager("/feed/rust", 3, 120, 48);
        assert!(p3.contains("Page 3 of 3"));
        assert!(p3.contains(r#"href="/feed/rust?page=2">← Newer</a>"#));
        assert!(p3.contains(r#"<span class="pager-btn disabled" aria-disabled="true">Older →</span>"#));
    }
}
