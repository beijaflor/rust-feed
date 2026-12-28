# Deploy Todo: `beijaflor.dev/feed/rust`

Check off each item as you complete it.

## 1. Open the project & sign in to Cloudflare

- [ ] Open the project directory:
  ```bash
  cd ~/Dropbox/github/rust-feed
  ```
- [ ] Sign in to Cloudflare via Wrangler:
  ```bash
  npx wrangler login
  ```

## 2. Create the D1 database & apply the schema

- [ ] Create the D1 database:
  ```bash
  npx wrangler d1 create rust-feed
  ```
- [ ] Copy the printed `database_id` into [wrangler.jsonc](wrangler.jsonc) (replace `REPLACE_WITH_D1_ID`).
- [ ] Apply the migration to production:
  ```bash
  npx wrangler d1 migrations apply rust-feed --remote
  ```

## 3. Upload ActivityPub signing keys

Keys were already generated in `keys/` during local setup (re-run `./scripts/genkey.sh` first if you want fresh production keys).

- [ ] Upload the private key secret:
  ```bash
  npx wrangler secret put PRIVATE_KEY_PEM < keys/private.pem
  ```
- [ ] Upload the public key secret:
  ```bash
  npx wrangler secret put PUBLIC_KEY_PEM < keys/public.pem
  ```
- [ ] Back up `keys/private.pem` safely (do **not** upload `DEV_ADMIN` to production).

## 4. Protect `/feed/rust/admin` with Cloudflare Access (free plan)

- [ ] Open **Cloudflare Dashboard → Zero Trust → Access → Applications → Add an application → Self-hosted**.
- [ ] Set **Application domain** to `beijaflor.dev` and **Path** to `feed/rust/admin*`.
- [ ] Add an **Allow** policy restricted to your email address (e.g., One-time PIN or Google/GitHub login).
- [ ] Save and copy your **Team Domain** (`<your-team>.cloudflareaccess.com`) and **Application Audience (AUD) Tag**.
- [ ] Update [wrangler.jsonc](wrangler.jsonc) with:
  - `ACCESS_TEAM_DOMAIN`
  - `ACCESS_AUD`
  - `ADMIN_EMAIL` (optional extra check)

## 5. (Optional) Enable Bluesky cross-posting

- [ ] In Bluesky: **Settings → Privacy and security → App passwords → Add App Password**.
- [ ] Upload your Bluesky handle and app password as Worker secrets:
  ```bash
  npx wrangler secret put BSKY_HANDLE
  npx wrangler secret put BSKY_APP_PASSWORD
  ```
- [ ] Set `"BSKY_PUBLIC_HANDLE"` in [wrangler.jsonc](wrangler.jsonc) to show the Bluesky link button on the public page.

## 6. Deploy

- [ ] Confirm `beijaflor.dev` is an active DNS zone in your Cloudflare account (proxied, orange cloud).
- [ ] Deploy the Worker:
  ```bash
  npx wrangler deploy
  ```
  > Only attaches `beijaflor.dev/feed/rust*` and `beijaflor.dev/.well-known/webfinger*` — the rest of `beijaflor.dev` stays untouched.

## 7. Verify live

- [ ] Open `https://beijaflor.dev/feed/rust` in a browser.
- [ ] Check WebFinger:
  ```bash
  curl "https://beijaflor.dev/.well-known/webfinger?resource=acct:rust@beijaflor.dev"
  ```
- [ ] Open `https://beijaflor.dev/feed/rust/admin`, confirm Cloudflare Access prompts you to log in, and publish a test link with a private memo.
- [ ] Search `@rust@beijaflor.dev` from Mastodon/Misskey, follow it, and confirm new links arrive (and memos never appear publicly).
