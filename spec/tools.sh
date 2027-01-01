# shellcheck shell=bash
# Source this file to get the two programs that check and draw the models. It downloads them once, into target/.
#   TLA2TOOLS   the TLC model checker. It needs Java 11 or later
#   STATECHART  the statechart command of pstack (https://github.com/backnotprop/pstack), which draws what TLC finds.
#               It needs Node 22.18 or later
# Set a variable before to use your own copy.
tools=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/target/spec-tools
if [[ -z ${TLA2TOOLS-} ]]; then
  export TLA2TOOLS=$tools/tla2tools-1.7.4.jar
  if [[ ! -s $TLA2TOOLS ]]; then
    mkdir -p "$tools"
    curl -fsSL --retry 3 -o "$TLA2TOOLS.new" https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar
    echo "936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88  $TLA2TOOLS.new" | shasum -a 256 -c - >&2
    mv "$TLA2TOOLS.new" "$TLA2TOOLS"
  fi
fi
if [[ -z ${STATECHART-} ]]; then
  pstack=b5c32a3cc6cf2cefbaf1e5c35b933d614635ad5f
  STATECHART=$tools/pstack-$pstack/skills/statechart/scripts/statechart
  if [[ ! -x $STATECHART ]]; then
    mkdir -p "$tools"
    curl -fsSL --retry 3 "https://codeload.github.com/backnotprop/pstack/tar.gz/$pstack" |
      tar -xz -C "$tools" "pstack-$pstack/skills/statechart" "pstack-$pstack/LICENSE"
  fi
fi
