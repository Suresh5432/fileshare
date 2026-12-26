#!/usr/bin/env bash
# Send one test email with the mail settings the server uses, to see that the mail
# service accepts them:
#
#   scripts/check-mail.sh you@example.com [deploy/production.env]
set -euo pipefail

to="${1:?usage: check-mail.sh you@example.com [env file]}"
file="${2:-$(dirname "${BASH_SOURCE[0]}")/../deploy/production.env}"
setting() { sed -n "s/^$1=//p" "$file" | tail -n 1; }

url="$(setting SHARELY_SMTP_URL)"
from="$(setting SHARELY_MAIL_FROM)"
if [[ -z "$url" || -z "$from" ]]; then
  echo "SHARELY_SMTP_URL and SHARELY_MAIL_FROM must be set in $file" >&2
  exit 2
fi
address="${from##*<}"
address="${address%>}"

options=(--silent --show-error --max-time 30 --crlf)
[[ "$url" == *tls=required* ]] && options+=(--ssl-reqd)

# The address holds a password, so curl reads it from a pipe, not its command line.
printf 'From: %s\nTo: %s\nSubject: Sharely test email\nDate: %s\n\nThe mail settings work.\n' \
  "$from" "$to" "$(LC_ALL=C date -u '+%a, %d %b %Y %H:%M:%S +0000')" |
  curl "${options[@]}" --config <(printf 'url = "%s"\n' "${url%%\?*}") \
    --mail-from "$address" --mail-rcpt "$to" --upload-file -
echo "the mail service accepted an email to $to; look for it, in the spam folder too"
