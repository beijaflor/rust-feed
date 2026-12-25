#!/usr/bin/env bash
# Generates the ActivityPub signing key pair and a .dev.vars for local development.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p keys
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out keys/private.pem
openssl pkey -in keys/private.pem -pubout -out keys/public.pem
{
  echo "PRIVATE_KEY_PEM=\"$(cat keys/private.pem)\""
  echo "PUBLIC_KEY_PEM=\"$(cat keys/public.pem)\""
  echo "DEV_ADMIN=\"1\""
} > .dev.vars
echo "Keys in ./keys, .dev.vars written."
echo "Upload to production with:"
echo "  npx wrangler secret put PRIVATE_KEY_PEM < keys/private.pem"
echo "  npx wrangler secret put PUBLIC_KEY_PEM  < keys/public.pem"
