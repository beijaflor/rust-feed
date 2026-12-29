(() => {
  // 1. Copy handle helper
  document.querySelectorAll('[data-copy]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(btn.dataset.copy);
        btn.classList.add('copied');
        setTimeout(() => btn.classList.remove('copied'), 1400);
      } catch {
        // Ignore clipboard errors in restricted contexts
      }
    });
  });

  // 2. Interactive Topology Specification Inspector
  const COMPONENTS = {
    worker: {
      kind: 'runtime · wasm32-unknown-unknown',
      title: 'Rust Wasm Worker',
      files: ['src/lib.rs', 'src/api.rs', 'Cargo.toml', 'wrangler.jsonc'],
      interfaces: 'HTTP fetch handler bound to beijaflor.dev/feed/rust* and beijaflor.dev/.well-known/webfinger*.',
      impl: 'Single crate compiled with worker = "=0.8.6" (d1 feature), worker-build 0.8.6, opt-level = "s", lto = true, codegen-units = 1, and wasm-opt. Outputs build/index.js (26.7 KB) and build/index_bg.wasm (801 KB).',
      limits: 'No persistent in-memory state across isolates; background fan-out runs inside ctx.waitUntil without durable retries.',
    },
    access: {
      kind: 'auth · zero trust jwt',
      title: 'Cloudflare Access Gate',
      files: ['src/access.rs', 'infra/main.tf'],
      interfaces: 'Guards all requests matching /feed/rust/admin* (including /admin/api/links). Expects Cf-Access-Jwt-Assertion header in production.',
      impl: 'Fetches JWKs from https://<ACCESS_TEAM_DOMAIN>/cdn-cgi/access/certs (requires HTTP 200), verifies RS256 signature via WebCrypto importKey("jwk"), and checks aud, iss, exp, and optional ADMIN_EMAIL (also accepts verified Service Token JWTs with non-empty common_name).',
      limits: 'Fails closed (403) when ACCESS_TEAM_DOMAIN or ACCESS_AUD is empty or contains REPLACE. DEV_ADMIN=1 bypass is for local .dev.vars only.',
    },
    d1: {
      kind: 'storage · sqlite binding',
      title: 'Cloudflare D1',
      files: ['src/db.rs', 'migrations/0001_init.sql'],
      interfaces: 'Worker binding DB (migrations_dir: migrations). Tables: links, memos, followers.',
      impl: 'Public queries (db::list_cursor, db::get) select only an explicit COLS list on links. Private memos live in a separate table joined only by db::list_admin_cursor. Delete executes as a two-statement db.batch.',
      limits: 'Free-tier row/storage limits apply. No full-text search index; tag filtering uses LIKE "% tag %" against space-padded tags.',
    },
    ogp: {
      kind: 'egress · metadata parser',
      title: 'Target URL (OGP Fetcher)',
      files: ['src/ogp.rs'],
      interfaces: 'Invoked synchronously by POST /feed/rust/admin/preview with user-supplied http/https URL.',
      impl: 'Scans <head> only for og:*, twitter:*, description, and <title> with a small entity decoder (no HTML parser dependency). Validates scheme before fetching.',
      limits: 'Skips non-html/xml content-types and content-length > 2,000,000 bytes; caps streamed body read at 262,144 bytes (256 KB). Returns empty metadata on upstream HTTP >= 400.',
    },
    fediverse: {
      kind: 'protocol · activitypub',
      title: 'Fediverse Servers (Inbox / Outbox)',
      files: ['src/ap.rs', 'src/sig.rs', 'src/crypto.rs'],
      interfaces: 'WebFinger JRD, Actor (Person), paginated outbox (?page=true), followers count, following, signed POST /inbox.',
      impl: 'Signs outbound GET/POST requests and verifies inbound POSTs using draft-cavage HTTP Signatures (rsa-sha256) backed by native WebCrypto SubtleCrypto. Supports case-insensitive/multi-value Digest and ±3600s Date check.',
      limits: 'Follow/Undo/Delete only; Likes, Boosts, and Replies return 202 and are ignored. Transient remote 5xx errors during fan-out are logged, not retried.',
    },
    bsky: {
      kind: 'egress · optional xrpc',
      title: 'Bluesky XRPC (Optional)',
      files: ['src/bsky.rs'],
      interfaces: 'createSession, uploadBlob, createRecord, deleteRecord against BSKY_SERVICE (default https://bsky.social).',
      impl: 'Activated only when BSKY_HANDLE and BSKY_APP_PASSWORD secrets are set. Posts link as app.bsky.embed.external with UTF-8 byte-offset hashtag facets.',
      limits: 'Thumbnail uploads are skipped if non-image, HTTP >= 400, or larger than 950,000 bytes. Errors are logged without failing link publication.',
    },
    readers: {
      kind: 'egress · html / atom',
      title: 'Browsers & Feed Readers',
      files: ['src/html.rs', 'src/style.css'],
      interfaces: 'GET /feed/rust, /tags/:tag, /links/:id, /feed.atom, /style.css, /avatar.png.',
      impl: 'Server-rendered HTML with embedded CSS (1h cache), 400x400 PNG avatar (24h cache), and cursor-based infinite scroll (24/chunk on HTML & tags, 30/chunk on /admin, ?partial=1&before= JSON, IntersectionObserver, content-visibility: auto below the fold, progressive ?before= fallback). Uses Cfg::path for browser links and Cfg::url for canonical ActivityPub/Atom/OGP URIs.',
      limits: 'Atom feed returns latest 50 links; outbox page returns latest 20.',
    },
  };

  const nodes = Array.from(document.querySelectorAll('.arch-node'));
  const buttons = Array.from(document.querySelectorAll('.node-btn'));
  const spec = {
    kind: document.getElementById('spec-kind'),
    title: document.getElementById('spec-title'),
    files: document.getElementById('spec-files'),
    interfaces: document.getElementById('spec-interfaces'),
    impl: document.getElementById('spec-impl'),
    limits: document.getElementById('spec-limits'),
  };

  function selectComponent(id) {
    const data = COMPONENTS[id];
    if (!data) return;

    nodes.forEach((n) => {
      n.dataset.active = String(n.dataset.node === id);
    });
    buttons.forEach((b) => {
      b.setAttribute('aria-pressed', String(b.dataset.node === id));
    });

    spec.kind.textContent = data.kind;
    spec.title.textContent = data.title;
    spec.files.innerHTML = data.files.map((f) => `<code>${f}</code>`).join('');
    spec.interfaces.textContent = data.interfaces;
    spec.impl.textContent = data.impl;
    spec.limits.textContent = data.limits;
  }

  nodes.forEach((node) => {
    node.addEventListener('click', () => selectComponent(node.dataset.node));
    node.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        selectComponent(node.dataset.node);
      }
    });
  });

  buttons.forEach((btn) => {
    btn.addEventListener('click', () => selectComponent(btn.dataset.node));
  });

  // 3. Accessible Tabs (selection follows focus + hidden="until-found" + beforematch)
  document.querySelectorAll('[role="tablist"]').forEach((tablist) => {
    const container = tablist.closest('.tabs-container');
    if (!container) return;
    const tabs = Array.from(tablist.querySelectorAll('[role="tab"]'));
    const panels = Array.from(container.querySelectorAll('[role="tabpanel"]'));

    function activateTab(selectedTab, shouldFocus = false) {
      tabs.forEach((tab) => {
        const isSelected = tab === selectedTab;
        tab.setAttribute('aria-selected', String(isSelected));
        tab.tabIndex = isSelected ? 0 : -1;
      });
      panels.forEach((panel) => {
        const isMatch = panel.getAttribute('aria-labelledby') === selectedTab.id;
        if (isMatch) {
          panel.removeAttribute('hidden');
          panel.tabIndex = 0;
        } else {
          panel.setAttribute('hidden', 'until-found');
          panel.removeAttribute('tabindex');
        }
      });
      selectedTab.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      if (shouldFocus) selectedTab.focus();
    }

    tabs.forEach((tab, index) => {
      tab.addEventListener('click', () => activateTab(tab, false));
      tab.addEventListener('keydown', (e) => {
        let nextIndex = null;
        if (e.key === 'ArrowRight') nextIndex = (index + 1) % tabs.length;
        else if (e.key === 'ArrowLeft') nextIndex = (index - 1 + tabs.length) % tabs.length;
        else if (e.key === 'Home') nextIndex = 0;
        else if (e.key === 'End') nextIndex = tabs.length - 1;

        if (nextIndex !== null) {
          e.preventDefault();
          activateTab(tabs[nextIndex], true);
        }
      });
    });

    panels.forEach((panel) => {
      panel.addEventListener('beforematch', () => {
        const owner = tabs.find((t) => t.id === panel.getAttribute('aria-labelledby'));
        if (owner) activateTab(owner, false);
      });
    });
  });
})();
