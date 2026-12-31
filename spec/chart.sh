#!/usr/bin/env bash
# Draws the state charts of Workflow.tla in docs/workflow.md, with the statechart command of pstack.
# Usage: spec/chart.sh           writes the charts into the file
#        spec/chart.sh --check   only fails when the file does not have the charts of the model
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
# shellcheck source=spec/tools.sh
source tools.sh
doc=../docs/workflow.md
work=$(mktemp -d "${TMPDIR:-/tmp}/groceries-chart.XXXXXX")
trap 'rm -rf "$work"' EXIT
cp "$doc" "$work/doc.md"

draw() { # NAME CONFIG EXPECTED_STATUS. The status is 1 when a rule breaks
  local status=0
  "$STATECHART" Workflow.tla --config "$2" --view Workflow.view.mjs --out "$work/$1" >"$work/$1.log" 2>&1 || status=$?
  if ((status != $3)); then
    cat "$work/$1.log" >&2
    exit 1
  fi
  # GitHub draws the colours only with these lines. The text stays dark, also in a dark theme.
  cat >>"$work/$1/chart.mmd" <<'END'
  classDef blue fill:#c3e0ff,stroke:#5b8fc7,color:#1c1c1c
  classDef purple fill:#e3d5ff,stroke:#8b6cc9,color:#1c1c1c
  classDef yellow fill:#f5e1ae,stroke:#b98a1f,color:#1c1c1c
  classDef teal fill:#bfe3df,stroke:#3f9188,color:#1c1c1c
END
  awk -v name="$1" -v chart="$work/$1/chart.mmd" '
    skip && $0 == "<!-- end of the chart -->" { skip = 0 }
    !skip
    $0 == "<!-- chart: " name " -->" {
      print "```mermaid"
      while ((getline line < chart) > 0) print line
      print "```"
      skip = 1
    }' "$work/doc.md" >"$work/new.md"
  mv "$work/new.md" "$work/doc.md"
}

draw workflow Workflow.cfg 0
draw old-design Workflow.old.cfg 1
if [[ ${1-} == --check ]]; then
  diff -u "$doc" "$work/doc.md" || {
    echo "docs/workflow.md has another chart than the model. Run spec/chart.sh" >&2
    exit 1
  }
else
  cp "$work/doc.md" "$doc"
fi
