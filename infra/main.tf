# Infrastructure as Code for rust-feed (Cloudflare Provider v5).
#
# Ownership boundary:
#   - Terraform / OpenTofu manages:
#       * Proxied apex AAAA 100:: placeholder DNS record for Workers routing
#       * D1 database resource
#       * Zero Trust organization (deny_unmatched_requests = false)
#       * Cloudflare Access One-time PIN identity provider
#       * Cloudflare Access Service Token & non_identity policy for the submit API
#       * Cloudflare Access Allow policy and Self-Hosted application for <domain><base_path>/admin*
#   - Wrangler (../wrangler.jsonc) manages:
#       * Rust Worker build & deployment
#       * Worker routes (<domain><base_path>*, <domain>/.well-known/webfinger*)
#       * D1 SQL migrations
#       * Worker secrets (PRIVATE_KEY_PEM, PUBLIC_KEY_PEM, optional Bluesky credentials)
#   - Existing DNS records (MX/TXT/DKIM/_domainconnect) and other Workers are intentionally unmanaged.

resource "cloudflare_dns_record" "apex_placeholder" {
  zone_id = var.zone_id
  name    = var.domain
  type    = "AAAA"
  content = "100::"
  proxied = true
  ttl     = 1
  comment = "Workers-only apex placeholder for rust-feed"
}

resource "cloudflare_d1_database" "rust_feed" {
  account_id = var.account_id
  name       = var.d1_database_name

  read_replication = {
    mode = "disabled"
  }

  lifecycle {
    prevent_destroy = true
  }
}

resource "cloudflare_zero_trust_organization" "this" {
  account_id                                  = var.account_id
  name                                        = var.zt_org_name
  auth_domain                                 = var.zt_auth_domain
  deny_unmatched_requests                     = false
  deny_unmatched_requests_exempted_zone_names = []

  lifecycle {
    prevent_destroy = true
    ignore_changes  = [login_design, service_token_inactivity]
  }
}

resource "cloudflare_zero_trust_access_identity_provider" "one_time_pin" {
  account_id = var.account_id
  name       = "One-time PIN"
  type       = "onetimepin"
  config     = {}

  depends_on = [cloudflare_zero_trust_organization.this]
}

resource "cloudflare_zero_trust_access_policy" "admin_allow" {
  account_id = var.account_id
  name       = "Allow rust-feed admin"
  decision   = "allow"

  include = [
    {
      email = {
        email = var.admin_email
      }
    }
  ]
}

resource "cloudflare_zero_trust_access_service_token" "submit_api" {
  account_id = var.account_id
  name       = "rust-feed submit API"
  duration   = "8760h"
}

resource "cloudflare_zero_trust_access_policy" "admin_service_auth" {
  account_id = var.account_id
  name       = "Service auth rust-feed API"
  decision   = "non_identity"

  include = [
    {
      service_token = {
        token_id = cloudflare_zero_trust_access_service_token.submit_api.id
      }
    }
  ]
}

resource "cloudflare_zero_trust_access_application" "admin" {
  account_id       = var.account_id
  name             = "rust-feed admin"
  type             = "self_hosted"
  domain           = "${var.domain}${var.base_path}/admin*"
  session_duration = "24h"

  policies = [
    {
      id         = cloudflare_zero_trust_access_policy.admin_allow.id
      precedence = 1
    },
    {
      id         = cloudflare_zero_trust_access_policy.admin_service_auth.id
      precedence = 2
    }
  ]
}
