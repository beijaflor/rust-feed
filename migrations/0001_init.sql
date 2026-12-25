CREATE TABLE links (
  id          TEXT PRIMARY KEY,
  url         TEXT NOT NULL,
  title       TEXT,
  description TEXT,
  image       TEXT,
  site_name   TEXT,
  tags        TEXT NOT NULL DEFAULT '',   -- space separated, padded: " async embedded "
  created_at  TEXT NOT NULL,
  bsky_uri    TEXT
);
CREATE INDEX links_created ON links(created_at DESC);

-- Private. Never federated, never rendered on public pages.
CREATE TABLE memos (
  link_id    TEXT PRIMARY KEY,
  body       TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE followers (
  actor        TEXT PRIMARY KEY,
  inbox        TEXT NOT NULL,
  shared_inbox TEXT,
  created_at   TEXT NOT NULL
);
