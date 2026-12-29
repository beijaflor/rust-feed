# Rust Links (`@rust@beijaflor.dev`)

A personal, federated link feed about Rust built in **Rust** for **Cloudflare Workers** + **D1** (fits on Cloudflare's free plan).

- **Public browser UI** at `https://beijaflor.dev/feed/rust` with OpenGraph preview cards, permalinks, and tag filtering.
- **ActivityPub federation** (`@rust@beijaflor.dev`) via WebFinger, Actor, Outbox (paginated `OrderedCollection`), Followers count, Following, Inbox (`Follow`/`Undo`/`Delete` with HTTP Signatures), and hashtags.
- **Atom feed** at `https://beijaflor.dev/feed/rust/feed.atom`.
- **Private memos** stored in a separate D1 `memos` table that public queries never select and ActivityPub activities never include.
- **Admin UI** at `https://beijaflor.dev/feed/rust/admin` protected by Cloudflare Zero Trust Access (JWT verified with WebCrypto).
- **Optional Bluesky cross-posting** via ATProto XRPC using an app password (no PDS required).

## Architecture

| File | Responsibility |
| --- | --- |
| [Cargo.toml](Cargo.toml) | Crate manifest (`worker = "=0.8.6"` with `d1` feature, `cdylib` + `rlib`). |
| [wrangler.jsonc](wrangler.jsonc) | Worker routes (`beijaflor.dev/feed/rust*` and `beijaflor.dev/.well-known/webfinger*`), D1 binding, public vars. |
| [migrations/0001_init.sql](migrations/0001_init.sql) | D1 schema (`links`, private `memos`, `followers`). |
| `src/lib.rs` | Request router and admin handlers. |
| `src/api.rs` | JSON admin API (`GET`/`POST`/`DELETE /feed/rust/admin/api/links`). |
| `src/ap.rs` | WebFinger, Actor, Note/Create/Delete activities, Outbox, Inbox, follower delivery. |
| `src/sig.rs` & `src/crypto.rs` | HTTP Signatures (`rsa-sha256`) using the Workers runtime's native WebCrypto API. |
| `src/ogp.rs` | OpenGraph / Twitter card metadata fetcher (content-type checked, capped at 256 KB read). |
| `src/bsky.rs` | Optional Bluesky cross-posting (`createRecord` / `deleteRecord` + thumbnail upload). |
| `src/access.rs` | Cloudflare Access JWT verification against `/cdn-cgi/access/certs`. |
| `src/html.rs` & `src/style.css` | Server-rendered HTML views, Atom XML, avatar, and stylesheet. |

## Local Development

Prerequisites: Rust (`rustc 1.88+`) with `wasm32-unknown-unknown` target, `worker-build 0.8.6`, Node.js, and OpenSSL.

```bash
# 1. Install dependencies and build tool (one-time)
npm install
cargo install worker-build --version 0.8.6 --locked

# 2. Generate RSA signing keys and local .dev.vars (sets DEV_ADMIN=1 for local dev)
./scripts/genkey.sh

# 3. Apply D1 migrations locally
npx wrangler d1 migrations apply rust-feed --local

# 4. Run unit tests & build
cargo test
worker-build --release

# 5. Start the local dev server
npx wrangler dev --port 8787
```

Useful local URLs:
- Public feed: `http://localhost:8787/feed/rust`
- Admin UI: `http://localhost:8787/feed/rust/admin`
- Atom feed: `http://localhost:8787/feed/rust/feed.atom`
- WebFinger: `http://localhost:8787/.well-known/webfinger?resource=acct:rust@beijaflor.dev`

## Production Deployment (`beijaflor.dev/feed/rust`)

The Worker attaches only two routes, leaving the rest of `beijaflor.dev` untouched:
- `beijaflor.dev/feed/rust*`
- `beijaflor.dev/.well-known/webfinger*`

### 1. Create the D1 database & apply migrations

```bash
npx wrangler d1 create rust-feed
```

Copy the returned `database_id` into `wrangler.jsonc` (replacing `REPLACE_WITH_D1_ID`), then run:

```bash
npx wrangler d1 migrations apply rust-feed --remote
```

### 2. Upload ActivityPub signing keys

If you haven't run `./scripts/genkey.sh` yet, run it (or generate dedicated production keys). Do **not** set `DEV_ADMIN` in production.

```bash
npx wrangler secret put PRIVATE_KEY_PEM < keys/private.pem
npx wrangler secret put PUBLIC_KEY_PEM  < keys/public.pem
```

### 3. Protect `/feed/rust/admin` with Cloudflare Access

1. In Cloudflare Zero Trust → **Access** → **Applications**, create a **Self-hosted** application protecting `beijaflor.dev/feed/rust/admin*`.
2. Add an Allow policy restricted to your email address.
3. Copy your team domain (`<team>.cloudflareaccess.com`) and Application Audience (AUD) tag into `wrangler.jsonc`:
   - `ACCESS_TEAM_DOMAIN`
   - `ACCESS_AUD`
   - `ADMIN_EMAIL` (optional extra check inside the Worker)

The Worker verifies the `Cf-Access-Jwt-Assertion` JWT signature, audience, issuer, expiration, and optional email on every `/admin` request.

### 4. Optional: Bluesky cross-posting

Create a Bluesky app password (**Settings → Privacy and security → App passwords**) and set:

```bash
npx wrangler secret put BSKY_HANDLE
npx wrangler secret put BSKY_APP_PASSWORD
```

Optionally set `"BSKY_PUBLIC_HANDLE"` in `wrangler.jsonc` (e.g. `"rustlinks.bsky.social"`) to show a Bluesky pill on the public page.

### 5. Deploy

```bash
npx wrangler deploy
```

### 6. Verify Federation

1. Check WebFinger:
   ```bash
   curl "https://beijaflor.dev/.well-known/webfinger?resource=acct:rust@beijaflor.dev"
   ```
2. Search for `@rust@beijaflor.dev` from Mastodon, Misskey, or GoToSocial and follow it.
3. Publish a link from `https://beijaflor.dev/feed/rust/admin` with a private memo and tags:
   - Confirm the post arrives for followers with hashtags.
   - Confirm the private memo only appears in `/admin` and never in public HTML, Atom, or ActivityPub responses.

## Submit API (JSON)

The Worker exposes a JSON admin API under `/feed/rust/admin/api/links`, protected by the same Cloudflare Access policy (browser session or Access Service Token provisioned in `infra/`):

- `GET /feed/rust/admin/api/links` — list links (includes private memos).
- `POST /feed/rust/admin/api/links` — submit a single link (`{ "url": "...", "tags": ["rust"], "memo": "..." }`) or a batch (`{ "links": [ ... ] }`, up to 20 per request). Optional flags: `fetch_ogp`, `skip_existing`, `federate`, `bsky`, `fallback_title`.
- `DELETE /feed/rust/admin/api/links/:id` — delete a link (sends ActivityPub `Delete` tombstone).

```bash
curl -sS -X POST "https://beijaflor.dev/feed/rust/admin/api/links" \
  -H "Content-Type: application/json" \
  -H "CF-Access-Client-Id: $CLIENT_ID" \
  -H "CF-Access-Client-Secret: $CLIENT_SECRET" \
  -d '{"url":"https://www.rust-lang.org/","tags":["rust","official"]}'
```

## Secret Checks (Local Git Hooks)

This repository uses local Git hooks (`.githooks/pre-commit`, `.githooks/pre-push`) backed by [scripts/secret-check.sh](scripts/secret-check.sh) and [.gitleaks.toml](.gitleaks.toml) to block forbidden files (`.dev.vars`, `keys/`, `*.pem`, `*.tfstate`, `*.tfvars`, `HANDOFF.md`), uncommented `DEV_ADMIN` entries in `wrangler.jsonc`, and leaked secrets.

```bash
# 1. Install gitleaks (required; hooks fail closed if missing)
brew install gitleaks

# 2. Enable the versioned hooks directory
git config core.hooksPath .githooks

# 3. Scan the full repository history manually
./scripts/secret-check.sh --history
```

On GitHub, also enable **Settings → Security → Code security → Secret scanning & Push protection** for server-side defense in depth.

## Architecture Landing Page (GitHub Pages)

A static technical architecture landing page lives in `docs/` (`docs/index.html`, `docs/styles.css`, `docs/app.js`, `docs/assets/avatar.png`, `docs/.nojekyll`).

You can publish it on GitHub Pages in either way:
- **GitHub Actions (recommended):** Push to `main` — [.github/workflows/pages.yml](.github/workflows/pages.yml) deploys `./docs` automatically when **Settings → Pages → Build and deployment → Source** is set to **GitHub Actions**.
- **Branch deployment:** Set **Settings → Pages → Source** to **Deploy from a branch**, branch `main`, folder `/docs`.
