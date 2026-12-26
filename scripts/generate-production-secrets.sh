#!/usr/bin/env sh
# Print fresh secrets for deploy/production.env. Run once per deployment and
# store the output in the secret manager; every instance must share the URL
# signing key and the recovery key, so do not regenerate them for an existing deployment. Payment
# provider secrets come from the providers themselves (see the runbook).
set -eu

if ! command -v openssl >/dev/null 2>&1; then
  echo "openssl is required" >&2
  exit 2
fi

echo "SHARELY_URL_SIGNING_KEY=$(openssl rand -hex 32)"
echo "SHARELY_RECOVERY_KEY=$(openssl rand -hex 32)"
echo "SHARELY_METRICS_TOKEN=$(openssl rand -hex 32)"
echo "# Only for deploy/compose.single-host.yml, which runs its own PostgreSQL:"
echo "POSTGRES_PASSWORD=$(openssl rand -hex 24)"
