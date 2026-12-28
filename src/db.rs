use serde::{Deserialize, Serialize};
use worker::wasm_bindgen::JsValue;
use worker::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Link {
    pub id: String,
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub site_name: Option<String>,
    pub tags: String,
    pub created_at: String,
    pub bsky_uri: Option<String>,
    /// Only populated by admin queries.
    #[serde(default)]
    pub memo: Option<String>,
}

impl Link {
    pub fn tag_list(&self) -> Vec<String> {
        self.tags.split_whitespace().map(String::from).collect()
    }
    pub fn display_title(&self) -> String {
        self.title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| self.url.clone())
    }
}

const COLS: &str =
    "l.id, l.url, l.title, l.description, l.image, l.site_name, l.tags, l.created_at, l.bsky_uri";

fn ov(o: &Option<String>) -> JsValue {
    o.as_deref().map(JsValue::from).unwrap_or(JsValue::NULL)
}

pub fn make_cursor(l: &Link) -> String {
    format!("{}|{}", l.created_at, l.id)
}

pub fn parse_cursor(raw: &str) -> Option<(&str, &str)> {
    let (ts, id) = raw.split_once('|')?;
    if ts.is_empty() || id.is_empty() {
        None
    } else {
        Some((ts, id))
    }
}

/// Public listing — never selects memos.
pub async fn list(db: &D1Database, tag: Option<&str>, limit: u32) -> Result<Vec<Link>> {
    Ok(list_cursor(db, tag, None, limit).await?.0)
}

/// Keyset cursor public listing — never selects memos.
/// Returns `(rows, next_cursor)` where `next_cursor` is `Some` when older rows remain.
pub async fn list_cursor(
    db: &D1Database,
    tag: Option<&str>,
    before: Option<(&str, &str)>,
    limit: u32,
) -> Result<(Vec<Link>, Option<String>)> {
    let fetch_n = (limit.saturating_add(1)) as f64;
    let stmt = match (tag, before) {
        (Some(t), Some((ts, id))) => db
            .prepare(format!(
                "SELECT {COLS} FROM links l \
                 WHERE l.tags LIKE ?1 AND (l.created_at < ?2 OR (l.created_at = ?2 AND l.id < ?3)) \
                 ORDER BY l.created_at DESC, l.id DESC LIMIT ?4"
            ))
            .bind(&[
                format!("% {t} %").into(),
                ts.into(),
                id.into(),
                fetch_n.into(),
            ])?,
        (Some(t), None) => db
            .prepare(format!(
                "SELECT {COLS} FROM links l WHERE l.tags LIKE ?1 \
                 ORDER BY l.created_at DESC, l.id DESC LIMIT ?2"
            ))
            .bind(&[format!("% {t} %").into(), fetch_n.into()])?,
        (None, Some((ts, id))) => db
            .prepare(format!(
                "SELECT {COLS} FROM links l \
                 WHERE (l.created_at < ?1 OR (l.created_at = ?1 AND l.id < ?2)) \
                 ORDER BY l.created_at DESC, l.id DESC LIMIT ?3"
            ))
            .bind(&[ts.into(), id.into(), fetch_n.into()])?,
        (None, None) => db
            .prepare(format!(
                "SELECT {COLS} FROM links l ORDER BY l.created_at DESC, l.id DESC LIMIT ?1"
            ))
            .bind(&[fetch_n.into()])?,
    };
    let mut rows = stmt.all().await?.results::<Link>()?;
    let next = if rows.len() > limit as usize {
        rows.truncate(limit as usize);
        rows.last().map(make_cursor)
    } else {
        None
    };
    Ok((rows, next))
}

pub async fn list_admin(db: &D1Database, limit: u32) -> Result<Vec<Link>> {
    Ok(list_admin_cursor(db, None, limit).await?.0)
}

pub async fn list_admin_cursor(
    db: &D1Database,
    before: Option<(&str, &str)>,
    limit: u32,
) -> Result<(Vec<Link>, Option<String>)> {
    let fetch_n = (limit.saturating_add(1)) as f64;
    let stmt = match before {
        Some((ts, id)) => db
            .prepare(format!(
                "SELECT {COLS}, m.body AS memo FROM links l LEFT JOIN memos m ON m.link_id = l.id \
                 WHERE (l.created_at < ?1 OR (l.created_at = ?1 AND l.id < ?2)) \
                 ORDER BY l.created_at DESC, l.id DESC LIMIT ?3"
            ))
            .bind(&[ts.into(), id.into(), fetch_n.into()])?,
        None => db
            .prepare(format!(
                "SELECT {COLS}, m.body AS memo FROM links l LEFT JOIN memos m ON m.link_id = l.id \
                 ORDER BY l.created_at DESC, l.id DESC LIMIT ?1"
            ))
            .bind(&[fetch_n.into()])?,
    };
    let mut rows = stmt.all().await?.results::<Link>()?;
    let next = if rows.len() > limit as usize {
        rows.truncate(limit as usize);
        rows.last().map(make_cursor)
    } else {
        None
    };
    Ok((rows, next))
}

pub async fn get(db: &D1Database, id: &str) -> Result<Option<Link>> {
    db.prepare(format!("SELECT {COLS} FROM links l WHERE l.id = ?1"))
        .bind(&[id.into()])?
        .first::<Link>(None)
        .await
}

pub async fn exists_by_url(db: &D1Database, url: &str) -> Result<bool> {
    let row = db
        .prepare("SELECT 1 AS ok FROM links WHERE url = ?1 LIMIT 1")
        .bind(&[url.into()])?
        .first::<f64>(Some("ok"))
        .await?;
    Ok(row.is_some())
}

pub async fn count(db: &D1Database, table: &str) -> Result<u32> {
    let n = db
        .prepare(format!("SELECT COUNT(*) AS n FROM {table}"))
        .first::<f64>(Some("n"))
        .await?;
    Ok(n.unwrap_or(0.0) as u32)
}

pub async fn count_tag(db: &D1Database, tag: &str) -> Result<u32> {
    let n = db
        .prepare("SELECT COUNT(*) AS n FROM links WHERE tags LIKE ?1")
        .bind(&[format!("% {tag} %").into()])?
        .first::<f64>(Some("n"))
        .await?;
    Ok(n.unwrap_or(0.0) as u32)
}

pub async fn insert(db: &D1Database, l: &Link) -> Result<()> {
    db.prepare(
        "INSERT INTO links (id, url, title, description, image, site_name, tags, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )
    .bind(&[
        l.id.as_str().into(),
        l.url.as_str().into(),
        ov(&l.title),
        ov(&l.description),
        ov(&l.image),
        ov(&l.site_name),
        l.tags.as_str().into(),
        l.created_at.as_str().into(),
    ])?
    .run()
    .await?;
    Ok(())
}

pub async fn set_memo(db: &D1Database, id: &str, body: &str) -> Result<()> {
    if body.trim().is_empty() {
        db.prepare("DELETE FROM memos WHERE link_id = ?1").bind(&[id.into()])?.run().await?;
    } else {
        db.prepare(
            "INSERT INTO memos (link_id, body, updated_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(link_id) DO UPDATE SET body = excluded.body, updated_at = excluded.updated_at",
        )
        .bind(&[id.into(), body.into(), crate::util::now_iso().into()])?
        .run()
        .await?;
    }
    Ok(())
}

pub async fn set_bsky(db: &D1Database, id: &str, uri: &str) -> Result<()> {
    db.prepare("UPDATE links SET bsky_uri = ?1 WHERE id = ?2")
        .bind(&[uri.into(), id.into()])?
        .run()
        .await?;
    Ok(())
}

pub async fn delete(db: &D1Database, id: &str) -> Result<()> {
    db.batch(vec![
        db.prepare("DELETE FROM memos WHERE link_id = ?1").bind(&[id.into()])?,
        db.prepare("DELETE FROM links WHERE id = ?1").bind(&[id.into()])?,
    ])
    .await?;
    Ok(())
}

pub async fn add_follower(db: &D1Database, actor: &str, inbox: &str, shared: Option<&str>) -> Result<()> {
    db.prepare(
        "INSERT INTO followers (actor, inbox, shared_inbox, created_at) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(actor) DO UPDATE SET inbox = excluded.inbox, shared_inbox = excluded.shared_inbox",
    )
    .bind(&[
        actor.into(),
        inbox.into(),
        shared.map(JsValue::from).unwrap_or(JsValue::NULL),
        crate::util::now_iso().into(),
    ])?
    .run()
    .await?;
    Ok(())
}

pub async fn remove_follower(db: &D1Database, actor: &str) -> Result<()> {
    db.prepare("DELETE FROM followers WHERE actor = ?1").bind(&[actor.into()])?.run().await?;
    Ok(())
}

/// Distinct delivery targets (shared inbox preferred).
pub async fn inboxes(db: &D1Database) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Row {
        inbox: String,
    }
    let rows = db
        .prepare("SELECT DISTINCT COALESCE(shared_inbox, inbox) AS inbox FROM followers")
        .all()
        .await?
        .results::<Row>()?;
    Ok(rows.into_iter().map(|r| r.inbox).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_cursor() {
        let l = Link {
            id: "lb4b8qo0000".into(),
            url: "https://example.com".into(),
            title: None,
            description: None,
            image: None,
            site_name: None,
            tags: String::new(),
            created_at: "2022-12-01T00:00:00.000Z".into(),
            bsky_uri: None,
            memo: None,
        };
        let c = make_cursor(&l);
        assert_eq!(c, "2022-12-01T00:00:00.000Z|lb4b8qo0000");
        assert_eq!(
            parse_cursor(&c),
            Some(("2022-12-01T00:00:00.000Z", "lb4b8qo0000"))
        );
        assert_eq!(parse_cursor("missing-sep"), None);
        assert_eq!(parse_cursor("|only-id"), None);
        assert_eq!(parse_cursor("only-ts|"), None);
        assert_eq!(parse_cursor(""), None);
    }
}
