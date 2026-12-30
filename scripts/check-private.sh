#!/bin/sh
# Fails when a file, an older version of a file or a commit message can contain personal data:
# an email address, a CPF, or a Brazilian mobile number. The repository is public, and git keeps every version.
# Usage: scripts/check-private.sh
set -eu
email='[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+\.[A-Za-z]{2,}'
cpf='(^|[^0-9.])[0-9]{3}\.?[0-9]{3}\.?[0-9]{3}-?[0-9]{2}([^0-9]|$)'
phone='(^|[^0-9])\(?[1-9][0-9]\)? ?9[0-9]{4}[- ]?[0-9]{4}([^0-9]|$)'

# Cargo.lock has only names and checksums of packages.
found=$({ git log --all --format=%B; git log --all -p -m --text --format= -- . ':!Cargo.lock' | grep -a '^+'; } |
  grep -aE "$email|$cpf|$phone" | grep -avE '@example\.(com|org)' | sort -u || true)
if [ -n "$found" ]; then
  # Do not print the lines. The log of a check is public too.
  echo "blocked: $(printf '%s\n' "$found" | wc -l | tr -d ' ') lines can contain personal data" >&2
  exit 1
fi
echo "no personal data found"
