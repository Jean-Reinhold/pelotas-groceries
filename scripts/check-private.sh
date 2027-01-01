#!/bin/sh
# Fails when a file, an older version of a file or a commit message can contain personal data:
# an email address, a CPF, or a Brazilian mobile number. The repository is public, and git keeps every version.
# Usage: scripts/check-private.sh
set -eu
email='[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+\.[A-Za-z]{2,}'
cpf='(^|[^0-9.])[0-9]{3}\.?[0-9]{3}\.?[0-9]{3}-?[0-9]{2}([^0-9]|$)'
phone='(^|[^0-9])\(?[1-9][0-9]\)? ?9[0-9]{4}[- ]?[0-9]{4}([^0-9]|$)'

# Nobody can own a name that ends with .example, so tests use such names.
example='@([A-Za-z0-9-]+\.example|example\.(com|org))([^A-Za-z0-9.-]|$)'
# Dependabot signs each commit with the support address of GitHub.
dependabot='^Signed-off-by: dependabot\[bot\] <support@github\.com>$'

# Cargo.lock has only names and checksums of packages. The bytes of a picture can look like an address by chance.
found=$({ git log --all --format=%B; git log --all -p -m --text --format= -- . ':!Cargo.lock' ':!*.png' ':!*.gif' ':!*.mp4' | grep -a '^+'; } |
  grep -aE "$email|$cpf|$phone" | grep -avE "$example|$dependabot" | sort -u || true)
if [ -n "$found" ]; then
  # Do not print the lines. The log of a check is public too.
  echo "blocked: $(printf '%s\n' "$found" | wc -l | tr -d ' ') lines can contain personal data" >&2
  exit 1
fi
echo "no personal data found"
