#!/usr/bin/env bash
# Start an S3-compatible server (SeaweedFS) with a bucket for the server tests,
# and print the SHARELY_S3_* settings to use. Credentials are enforced, so the
# tests exercise request signing. Test-only credentials; nothing is kept.
set -euo pipefail

port="${S3_TEST_PORT:-8333}"
config_dir="$(mktemp -d)"
cat > "$config_dir/s3.json" <<'JSON'
{"identities":[{"name":"test","credentials":[{"accessKey":"sharelytest","secretKey":"sharelytest-secret"}],"actions":["Admin","Read","Write","List","Tagging"]}]}
JSON
chmod 755 "$config_dir"
chmod 644 "$config_dir/s3.json"

docker run -d --rm --name sharely-test-s3 -p "127.0.0.1:$port:8333" \
  -v "$config_dir:/etc/sw:ro" chrislusf/seaweedfs:4.58 \
  server -s3 -s3.config=/etc/sw/s3.json >/dev/null

for _ in $(seq 1 60); do
  if echo "s3.bucket.create -name sharely" | docker exec -i sharely-test-s3 weed shell 2>/dev/null \
      | grep -q "created bucket\|already exists"; then
    break
  fi
  sleep 1
done
# Unsigned requests must be refused, or signing is not being tested.
status="$(curl -s -o /dev/null -w '%{http_code}' -X PUT --data-binary x "http://127.0.0.1:$port/sharely/probe")"
if [ "$status" != "403" ]; then
  echo "test S3 server is not enforcing credentials (unsigned PUT answered $status)" >&2
  exit 1
fi

cat <<ENV
SHARELY_S3_ENDPOINT=http://127.0.0.1:$port
SHARELY_S3_BUCKET=sharely
SHARELY_S3_ACCESS_KEY_ID=sharelytest
SHARELY_S3_SECRET_ACCESS_KEY=sharelytest-secret
ENV
