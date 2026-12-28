output "dns_record_id" {
  description = "ID of the proxied apex AAAA placeholder DNS record."
  value       = cloudflare_dns_record.apex_placeholder.id
}

output "d1_database_id" {
  description = "D1 database UUID (paste into wrangler.jsonc d1_databases[0].database_id)."
  value       = cloudflare_d1_database.rust_feed.id
}

output "access_team_domain" {
  description = "Cloudflare Access team domain (paste into wrangler.jsonc vars.ACCESS_TEAM_DOMAIN)."
  value       = cloudflare_zero_trust_organization.this.auth_domain
}

output "access_idp_id" {
  description = "ID of the One-time PIN identity provider."
  value       = cloudflare_zero_trust_access_identity_provider.one_time_pin.id
}

output "access_policy_id" {
  description = "ID of the reusable Allow policy for the admin UI."
  value       = cloudflare_zero_trust_access_policy.admin_allow.id
}

output "access_app_id" {
  description = "ID of the Self-Hosted Cloudflare Access application."
  value       = cloudflare_zero_trust_access_application.admin.id
}

output "access_aud" {
  description = "Application Audience (AUD) tag (paste into wrangler.jsonc vars.ACCESS_AUD)."
  value       = cloudflare_zero_trust_access_application.admin.aud
}

output "api_service_token_id" {
  description = "ID of the Cloudflare Access Service Token for the submit API."
  value       = cloudflare_zero_trust_access_service_token.submit_api.id
}

output "api_client_id" {
  description = "CF-Access-Client-Id header value for the submit API."
  value       = cloudflare_zero_trust_access_service_token.submit_api.client_id
}

output "api_client_secret" {
  description = "CF-Access-Client-Secret header value for the submit API (sensitive)."
  value       = cloudflare_zero_trust_access_service_token.submit_api.client_secret
  sensitive   = true
}
