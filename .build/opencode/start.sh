#!/bin/sh
set -eu
: "${OPENCODE_PASSWORD:?OpenCode requires a password}"
umask 077
cfg="$HOME/.config/opencode"
mkdir -p "$cfg" "$HOME/Projects"
if [ ! -e "$cfg/AGENTS.md" ]; then
  cp /opt/nivora/AGENTS.md "$cfg/"
fi
if [ ! -e "$cfg/opencode.json" ] && [ ! -e "$cfg/opencode.jsonc" ]; then
  cp /opt/nivora/opencode.json "$cfg/"
fi
cd "$HOME/Projects"
exec opencode serve --hostname 0.0.0.0 --port 4096
