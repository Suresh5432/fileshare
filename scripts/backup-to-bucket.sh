#!/usr/bin/env sh
# Copy a backup file to an S3-compatible bucket, fetch one back, or remove one.
#
#   backup-to-bucket.sh put    backups/sharely-<stamp>.dump
#   backup-to-bucket.sh get    restore/sharely-<stamp>.dump    (writes that file)
#   backup-to-bucket.sh delete sharely-<stamp>.dump
#
# Needs curl 7.75 or later and SHARELY_BACKUP_S3_BUCKET, SHARELY_S3_ENDPOINT,
# SHARELY_S3_ACCESS_KEY_ID and SHARELY_S3_SECRET_ACCESS_KEY; SHARELY_S3_REGION
# defaults to us-east-1. The bucket is addressed as <endpoint>/<bucket>/<file>.
set -eu

action="${1:-}"
file="${2:-}"
for name in SHARELY_BACKUP_S3_BUCKET SHARELY_S3_ENDPOINT SHARELY_S3_ACCESS_KEY_ID SHARELY_S3_SECRET_ACCESS_KEY; do
  eval "value=\${$name:-}"
  if [ -z "$value" ]; then
    echo "$name is required" >&2
    exit 2
  fi
done
case "$SHARELY_S3_ENDPOINT" in
  https://* | http://127.0.0.1:* | http://localhost:*) ;;
  *)
    echo "SHARELY_S3_ENDPOINT must be https" >&2
    exit 2
    ;;
esac
name="$(basename "$file")"
case "$name" in
  sharely-*.dump | sharely-*.dump.sha256) ;;
  *)
    echo "usage: $0 put|get|delete sharely-<stamp>.dump[.sha256]" >&2
    exit 2
    ;;
esac
url="${SHARELY_S3_ENDPOINT%/}/$SHARELY_BACKUP_S3_BUCKET/$name"

# The key goes to curl on standard input, so it is not in the process list.
request() {
  printf 'user = "%s:%s"\n' "$SHARELY_S3_ACCESS_KEY_ID" "$SHARELY_S3_SECRET_ACCESS_KEY" |
    curl --config - --silent --show-error --fail --max-time 600 \
      --aws-sigv4 "aws:amz:${SHARELY_S3_REGION:-us-east-1}:s3" "$@"
}

# The hash of an empty body.
empty=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855

case "$action" in
  put)
    hash="$(sha256sum "$file" | awk '{print $1}')"
    request --request PUT --upload-file "$file" \
      --header "x-amz-content-sha256: $hash" --output /dev/null "$url"
    echo "copied $name to the bucket"
    ;;
  get)
    if [ -e "$file" ]; then
      echo "$file is already there" >&2
      exit 2
    fi
    request --output "$file" --header "x-amz-content-sha256: $empty" "$url"
    echo "fetched $name from the bucket"
    ;;
  delete)
    request --request DELETE --output /dev/null \
      --header "x-amz-content-sha256: $empty" "$url"
    echo "removed $name from the bucket"
    ;;
  *)
    echo "usage: $0 put|get|delete sharely-<stamp>.dump[.sha256]" >&2
    exit 2
    ;;
esac
