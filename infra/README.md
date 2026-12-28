# Cloudflare Infrastructure (Terraform / OpenTofu)

Terraform / OpenTofu configuration (Cloudflare Provider `~> 5.0`) for the account- and zone-level resources backing `rust-feed`.

## Ownership Boundary

| Managed by | Resources |
| --- | --- |
| **Terraform / OpenTofu (`infra/`)** | Proxied apex `AAAA 100::` DNS placeholder, D1 database, Zero Trust organization (`deny_unmatched_requests = false`), One-time PIN identity provider, reusable Access Allow policy, Access Service Token & `non_identity` policy, Self-Hosted Access application (`<domain><base_path>/admin*`) |
| **Wrangler (`wrangler.jsonc`)** | Rust Worker build & deploy, Worker routes (`<domain><base_path>*`, `<domain>/.well-known/webfinger*`), D1 SQL migrations, Worker secrets (`PRIVATE_KEY_PEM`, `PUBLIC_KEY_PEM`, optional Bluesky credentials) |
| **Unmanaged (untouched)** | Existing DNS records (MX/TXT/DKIM/`_domainconnect`) and any other Workers in the account |

Keeping these boundaries separate prevents state conflicts between Terraform and Wrangler.

## Prerequisites

Install either OpenTofu or Terraform:

```bash
# OpenTofu (recommended open-source fork)
brew install opentofu

# or Terraform
brew install hashicorp/tap/terraform
```

## Scoped API Token (Ephemeral)

Create a Custom API Token in **Cloudflare Dashboard → Profile → API Tokens → Create Token → Create Custom Token**, scoped strictly to your target account and zone (no access to other accounts or zones).

### Required Permissions

| Scope | Resource | Access | Used by |
| --- | --- | --- | --- |
| `Account` | **D1** | `Edit` | OpenTofu + Wrangler |
| `Account` | **Access: Organizations, Identity Providers, and Groups** | `Edit` | OpenTofu |
| `Account` | **Access: Apps and Policies** | `Edit` | OpenTofu |
| `Account` | **Access: Service Tokens** | `Edit` | OpenTofu |
| `Zone` | **DNS** | `Edit` | OpenTofu |
| `Account` | **Workers Scripts** | `Edit` | Wrangler |
| `Account` | **Account Settings** | `Read` | Wrangler |
| `Zone` | **Workers Routes** | `Edit` | Wrangler |
| `Zone` | **Zone** | `Read` | Wrangler |

You can create one combined token (all 9 rows) or split it into two tighter tokens (5 rows for OpenTofu, 5 rows for Wrangler — `Account → D1 → Edit` is shared).

### Resource Scoping

- **Account Resources:** `Include` → `Specific account` → *(target account)*
- **Zone Resources:** `Include` → `Specific zone` → *(target zone)*

### Ephemeral Workflow

The live Worker never uses this token at runtime (it only uses its D1 binding and signing key secrets), so keep the token short-lived:

1. Under **TTL**, set **End Date** to tomorrow (1-day safety backstop).
2. Read the token into memory without saving it to disk or shell history (zsh):

   ```zsh
   read -s "CLOUDFLARE_API_TOKEN?Token: "; echo
   export CLOUDFLARE_API_TOKEN
   export CLOUDFLARE_ACCOUNT_ID="<your-account-id>"
   ```

   *(Never commit tokens or `terraform.tfvars`.)*
3. Run your `tofu` / `npx wrangler` commands.
4. Clean up immediately afterward:
   - Delete the token in **Profile → API Tokens → `•••` → Delete**.
   - Run `unset CLOUDFLARE_API_TOKEN` in your shell.

## Setup

1. Copy the example variables file and fill in your values (already gitignored):

   ```bash
   cd infra
   cp terraform.tfvars.example terraform.tfvars
   ```

2. Initialize providers:

   ```bash
   tofu init   # or: terraform init
   ```

3. For a brand-new environment, preview and apply:

   ```bash
   tofu plan
   tofu apply
   ```

4. If the resources already exist, import them into state first (then run `tofu plan` to verify zero destructive changes):

   ```bash
   tofu import cloudflare_dns_record.apex_placeholder "<ZONE_ID>/<DNS_RECORD_ID>"
   tofu import cloudflare_d1_database.rust_feed "<ACCOUNT_ID>/<D1_DATABASE_ID>"
   tofu import cloudflare_zero_trust_organization.this "<ACCOUNT_ID>"
   tofu import cloudflare_zero_trust_access_identity_provider.one_time_pin "<ACCOUNT_ID>/<IDP_ID>"
   tofu import cloudflare_zero_trust_access_policy.admin_allow "<ACCOUNT_ID>/<ACCESS_POLICY_ID>"
   tofu import cloudflare_zero_trust_access_application.admin "accounts/<ACCOUNT_ID>/<ACCESS_APP_ID>"
   tofu plan
   ```

5. Print the outputs needed for `../wrangler.jsonc`:

   ```bash
   tofu output
   ```

   Map:
   - `d1_database_id` → `d1_databases[0].database_id`
   - `access_team_domain` → `vars.ACCESS_TEAM_DOMAIN`
   - `access_aud` → `vars.ACCESS_AUD`

## Submit API (Service Token)

After `tofu apply`, read the Service Token credentials from state outputs and pass them as Cloudflare Access headers:

```zsh
CLIENT_ID=$(tofu -chdir=infra output -raw api_client_id)
CLIENT_SECRET=$(tofu -chdir=infra output -raw api_client_secret)

curl -sS -X POST "https://beijaflor.dev/feed/rust/admin/api/links" \
  -H "Content-Type: application/json" \
  -H "CF-Access-Client-Id: $CLIENT_ID" \
  -H "CF-Access-Client-Secret: $CLIENT_SECRET" \
  -d '{"url":"https://www.rust-lang.org/","tags":["rust"]}'
```

## Safety Guards

- `cloudflare_d1_database.rust_feed` and `cloudflare_zero_trust_organization.this` set `lifecycle { prevent_destroy = true }`.
- `cloudflare_zero_trust_organization.this` sets `deny_unmatched_requests = false` so unrelated hosts and paths in the account are never blocked by Access.
