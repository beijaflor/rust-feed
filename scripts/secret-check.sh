#!/usr/bin/env bash
set -euo pipefail

MODE="${1:---staged}"
ROOT="$(git rev-parse --show-toplevel)"

usage() {
  echo "Usage: $0 [--staged | --history | --guardrails-only]" >&2
  exit 2
}

case "$MODE" in
  --staged|--history|--guardrails-only) ;;
  *) usage ;;
esac

FAIL=0

# 1. Check forbidden files
if [ "$MODE" = "--staged" ]; then
  FILES="$(git -C "$ROOT" diff --cached --name-only --diff-filter=ACMR)"
else
  FILES="$(git -C "$ROOT" ls-files)"
fi

if [ -n "$FILES" ]; then
  while IFS= read -r file; do
    [ -z "$file" ] && continue
    if [[ "$file" =~ (^|/)\.dev\.vars$ ]] \
      || [[ "$file" =~ ^keys/ ]] \
      || [[ "$file" =~ \.pem$ ]] \
      || [[ "$file" =~ \.tfstate(\.|$) ]] \
      || ( [[ "$file" =~ \.tfvars$ ]] && [[ ! "$file" =~ \.tfvars\.example$ ]] ) \
      || [[ "$file" =~ (^|/)HANDOFF\.md$ ]]; then
      echo "ERROR: Forbidden file tracked/staged: $file" >&2
      FAIL=1
    fi
  done <<< "$FILES"
fi

# 2. Check wrangler.jsonc for uncommented "DEV_ADMIN"
WRANGLER_CONTENT=""
if [ "$MODE" = "--staged" ]; then
  if git -C "$ROOT" diff --cached --name-only --diff-filter=ACMR | grep -qx 'wrangler\.jsonc'; then
    WRANGLER_CONTENT="$(git -C "$ROOT" show :wrangler.jsonc)"
  fi
else
  if [ -f "$ROOT/wrangler.jsonc" ]; then
    WRANGLER_CONTENT="$(cat "$ROOT/wrangler.jsonc")"
  fi
fi

if [ -n "$WRANGLER_CONTENT" ]; then
  MATCHES="$(printf '%s\n' "$WRANGLER_CONTENT" | grep -nE '"DEV_ADMIN"' | grep -vE '^[0-9]+:[[:space:]]*//' || true)"
  if [ -n "$MATCHES" ]; then
    echo "ERROR: Uncommented DEV_ADMIN found in wrangler.jsonc:" >&2
    printf '%s\n' "$MATCHES" >&2
    FAIL=1
  fi
fi

if [ "$FAIL" -ne 0 ]; then
  echo "Secret check guardrails failed." >&2
  exit 1
fi

if [ "$MODE" = "--guardrails-only" ]; then
  echo "Guardrails passed."
  exit 0
fi

# 3. Run gitleaks (fail-closed if missing)
if ! command -v gitleaks >/dev/null 2>&1; then
  echo "ERROR: gitleaks is not installed. Install it with: brew install gitleaks" >&2
  exit 1
fi

CONFIG="$ROOT/.gitleaks.toml"
if [ "$MODE" = "--staged" ]; then
  gitleaks protect --staged --redact --verbose --config "$CONFIG"
else
  gitleaks git --redact --verbose --config "$CONFIG" "$ROOT"
fi
