#!/bin/sh
set -eu
: "${SETUP_KEY:?Missing Umbrel key}"
umask 077
cfg="$HOME/.config/opencode"
mkdir -p "$cfg" "$HOME/Projects"
if [ ! -e "$cfg/opencode.json" ] && [ ! -e "$cfg/opencode.jsonc" ]; then
  cp /opt/nivora/opencode.json "$cfg/"
fi
cd "$HOME/Projects"
exec opencode-gateway
