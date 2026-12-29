//! Server-rendered pages, Atom feed and stylesheet.

use crate::{db, ogp::Card, util::*, Cfg};
use worker::*;

const CSS: &str = include_str!("style.css");
const AVATAR: &[u8] = include_bytes!("../assets/avatar.png");
const PUBLIC_CHUNK_SIZE: u32 = 24;
const ADMIN_CHUNK_SIZE: u32 = 30;
const ABOVE_FOLD_CARDS: usize = 9;

fn query_param(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

fn is_partial(url: &Url) -> bool {
    query_param(url, "partial").as_deref() == Some("1")
}

fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
    out
}

fn more_sentinel(base_path: &str, target_selector: &str, next: Option<&str>, total: u32) -> String {
    match next {
        Some(cursor) => {
            let fallback = format!("{base_path}?before={}", pct_encode(cursor));
            format!(
                r#"<div class="feed-more" data-endpoint="{}" data-target="{}" data-next="{}" aria-live="polite"><a class="pager-btn more-btn" href="{}">Load older links →</a><span class="more-status" hidden>Loading…</span></div>"#,
                esc(base_path),
                esc(target_selector),
                esc(cursor),
                esc(&fallback),
            )
        }
        None if total > 0 => format!(
            r#"<div class="feed-more done" aria-live="polite"><span class="more-status">End of feed · {total} links</span></div>"#
        ),
        None => String::new(),
    }
}

fn partial_json(html: String, next: Option<String>, private: bool) -> Result<Response> {
    let body = serde_json::json!({ "html": html, "next": next }).to_string();
    let mut r = typed(body, "application/json; charset=utf-8")?;
    if private {
        r.headers_mut().set("cache-control", "private, no-store")?;
    }
    Ok(r)
}

const SCRIPT_JS: &str = r#"<script>
document.querySelectorAll('[data-copy]').forEach(b=>b.addEventListener('click',async()=>{
  try{await navigator.clipboard.writeText(b.dataset.copy);b.classList.add('copied');
  setTimeout(()=>b.classList.remove('copied'),1400);}catch(e){}
}));
const fallbackThumb=img=>{
  const box=img.closest('.thumb');
  if(!box)return;
  box.classList.add('thumb-empty');
  box.textContent='🦀';
};
document.addEventListener('error',e=>{
  if(e.target&&e.target.matches&&e.target.matches('.thumb img'))fallbackThumb(e.target);
},true);
document.querySelectorAll('.thumb img').forEach(img=>{
  if(img.complete&&img.naturalWidth===0)fallbackThumb(img);
});
(()=>{
  const el=document.querySelector('.feed-more[data-next]');
  if(!el)return;
  const endpoint=el.dataset.endpoint;
  const target=document.querySelector(el.dataset.target);
  const btn=el.querySelector('.more-btn');
  const status=el.querySelector('.more-status');
  if(!target||!btn||!status)return;
  let next=el.dataset.next;
  let busy=false;
  let observer=null;
  const observe=()=>{
    if('IntersectionObserver' in window&&!observer){
      observer=new IntersectionObserver(entries=>{
        if(entries.some(e=>e.isIntersecting))loadMore();
      },{rootMargin:'600px 0px'});
      observer.observe(el);
    }
  };
  const stop=()=>{if(observer){observer.disconnect();observer=null;}};
  async function loadMore(){
    if(busy||!next)return;
    busy=true;
    status.textContent='Loading…';
    status.hidden=false;
    btn.hidden=true;
    try{
      const r=await fetch(endpoint+'?partial=1&before='+encodeURIComponent(next),{
        credentials:'same-origin',
        headers:{'Accept':'application/json'}
      });
      if(!r.ok)throw new Error('HTTP '+r.status);
      const data=await r.json();
      if(data.html)target.insertAdjacentHTML('beforeend',data.html);
      next=data.next||'';
      if(next){
        btn.textContent='Load older links →';
        btn.href=endpoint+'?before='+encodeURIComponent(next);
        btn.hidden=false;
        status.hidden=true;
      }else{
        stop();
        el.classList.add('done');
        btn.remove();
        status.textContent='All links loaded';
        status.hidden=false;
      }
    }catch(e){
      stop();
      btn.textContent='Retry loading more';
      btn.hidden=false;
      status.textContent='Could not load more links';
      status.hidden=false;
    }finally{
      busy=false;
    }
  }
  btn.addEventListener('click',e=>{
    e.preventDefault();
    observe();
    loadMore();
  });
  observe();
})();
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
        js = SCRIPT_JS,
    )
}

fn card(cfg: &Cfg, l: &db::Link, big: bool, deferred: bool) -> String {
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
    let cls = if big {
        "card card-big"
    } else if deferred {
        "card card-deferred"
    } else {
        "card"
    };
    format!(
        r#"<article class="{cls}" id="l-{id}">
  {thumb}
  <div class="body">
    <div class="meta"><span class="site">{site}</span><time datetime="{ts}">{date}</time></div>
    <h2 class="title"><a href="{url}" target="_blank" rel="noopener">{title}</a></h2>
    {desc}
    <div class="row"><div class="tags">{tags}</div><a class="perma" href="{perma}" aria-label="Permalink">↗</a></div>
  </div>
</article>"#,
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
    let before = query_param(url, "before");
    let cursor = before.as_deref().and_then(db::parse_cursor);
    let (links, next) = db::list_cursor(&db, tag.as_deref(), cursor, PUBLIC_CHUNK_SIZE).await?;
    if is_partial(url) {
        let html: String = links.iter().map(|l| card(cfg, l, false, true)).collect();
        return partial_json(html, next, false);
    }
    let total_all = db::count(&db, "links").await?;
    let filtered_total = match tag.as_deref() {
        Some(t) => db::count_tag(&db, t).await?,
        None => total_all,
    };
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
        links
            .iter()
            .enumerate()
            .map(|(i, l)| card(cfg, l, false, i >= ABOVE_FOLD_CARDS))
            .collect()
    };
    let base_path = match tag.as_deref() {
        Some(t) => cfg.path(&format!("/tags/{t}")),
        None => cfg.path(""),
    };
    let more = more_sentinel(&base_path, ".grid", next.as_deref(), filtered_total);
    let body = format!(
        r#"{}<main class="wrap">{heading}<div class="grid">{cards}</div>{more}</main>"#,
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
        card(cfg, &l, true, false),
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

fn admin_item(cfg: &Cfg, l: &db::Link, deferred: bool) -> String {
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
        card = card(cfg, l, false, deferred),
        b = esc(&cfg.path("")),
        id = esc(&l.id),
        memo = esc(l.memo.as_deref().unwrap_or("")),
        bsky = if l.bsky_uri.is_some() { r#" <span class="muted">· on Bluesky</span>"# } else { "" },
    )
}

pub async fn admin(env: &Env, cfg: &Cfg, url: &Url) -> Result<Response> {
    let db = env.d1("DB")?;
    let before = query_param(url, "before");
    let cursor = before.as_deref().and_then(db::parse_cursor);
    let (links, next) = db::list_admin_cursor(&db, cursor, ADMIN_CHUNK_SIZE).await?;
    if is_partial(url) {
        let html: String = links.iter().map(|l| admin_item(cfg, l, true)).collect();
        return partial_json(html, next, true);
    }
    let total_links = db::count(&db, "links").await?;
    let followers = db::count(&db, "followers").await?;
    let items: String = links
        .iter()
        .enumerate()
        .map(|(i, l)| admin_item(cfg, l, i >= ABOVE_FOLD_CARDS))
        .collect();
    let more = more_sentinel(&cfg.path("/admin"), ".adminlist", next.as_deref(), total_links);
    let inner = format!(
        r#"<h1>Add a link</h1>
<p class="muted">{followers} fediverse followers · {total_links} links</p>
<form method="post" action="{b}/admin/preview" class="add">
  <input type="url" name="url" id="add-url" required placeholder="https://…" autofocus>
  <button type="submit" id="fetch-card">Fetch card</button>
</form>
<div class="adminlist">{items}</div>{more}"#,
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

    fn sample_cfg() -> Cfg {
        Cfg {
            domain: "beijaflor.dev".into(),
            base: "/feed/rust".into(),
            username: "rust".into(),
            display_name: "Rust Links".into(),
            summary: "Summary".into(),
            bsky_public: String::new(),
        }
    }

    fn sample_link() -> db::Link {
        db::Link {
            id: "lb4b8qo0000".into(),
            url: "https://example.com".into(),
            title: Some("Example".into()),
            description: None,
            image: None,
            site_name: Some("example.com".into()),
            tags: " wasm ".into(),
            created_at: "2022-12-01T00:00:00.000Z".into(),
            bsky_uri: None,
            memo: None,
        }
    }

    #[test]
    fn renders_more_sentinel() {
        let s = more_sentinel(
            "/feed/rust",
            ".grid",
            Some("2024-12-01T00:00:00.000Z|m49hayo0026"),
            1074,
        );
        assert!(s.contains(r#"data-endpoint="/feed/rust""#));
        assert!(s.contains(r#"data-target=".grid""#));
        assert!(s.contains(r#"data-next="2024-12-01T00:00:00.000Z|m49hayo0026""#));
        assert!(s.contains(r#"href="/feed/rust?before=2024-12-01T00%3A00%3A00.000Z%7Cm49hayo0026""#));

        let done = more_sentinel("/feed/rust", ".grid", None, 42);
        assert!(done.contains("End of feed · 42 links"));
        assert!(!done.contains("data-next"));

        assert_eq!(more_sentinel("/feed/rust", ".grid", None, 0), "");
    }

    #[test]
    fn card_defers_only_when_not_big() {
        let cfg = sample_cfg();
        let l = sample_link();
        assert!(card(&cfg, &l, false, true).contains(r#"class="card card-deferred""#));
        assert!(card(&cfg, &l, false, false).contains(r#"class="card""#));
        assert!(card(&cfg, &l, true, true).contains(r#"class="card card-big""#));
    }

    #[test]
    fn parses_query_and_partial_flag() {
        let u = Url::parse("https://beijaflor.dev/feed/rust?partial=1&before=a%7Cb").unwrap();
        assert!(is_partial(&u));
        assert_eq!(query_param(&u, "before").as_deref(), Some("a|b"));
        assert!(!is_partial(&Url::parse("https://beijaflor.dev/feed/rust").unwrap()));
    }
}
