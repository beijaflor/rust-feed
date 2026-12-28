variable "account_id" {
  description = "Cloudflare account ID (Private account owning the zone)."
  type        = string
}

variable "zone_id" {
  description = "Cloudflare zone ID for the target domain."
  type        = string
}

variable "domain" {
  description = "Root domain serving the feed."
  type        = string
  default     = "beijaflor.dev"
}

variable "base_path" {
  description = "Base URL path where the feed is mounted."
  type        = string
  default     = "/feed/rust"
}

variable "d1_database_name" {
  description = "Name of the D1 database bound as DB in wrangler.jsonc."
  type        = string
  default     = "rust-feed"
}

variable "zt_org_name" {
  description = "Cloudflare Zero Trust organization display name."
  type        = string
  default     = "beijaflor"
}

variable "zt_auth_domain" {
  description = "Cloudflare Access team domain (bare hostname, e.g. my-team.cloudflareaccess.com)."
  type        = string
}

variable "admin_email" {
  description = "Email address allowed to access the admin UI via Cloudflare Access."
  type        = string
}
