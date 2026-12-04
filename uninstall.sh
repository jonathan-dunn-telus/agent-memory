#!/bin/sh
set -eu

REPO="jonathan-dunn-telus/agent-memory"
BIN="agent-memory"
INSTALL_DIR="${INSTALL_DIR:-$HOME/.local/bin}"
DATA_HOME="${AGENT_MEMORY_HOME:-$HOME/.agent-memory}"
KEEP_DATA="${KEEP_DATA:-0}"
DRY_RUN="${DRY_RUN:-0}"

color=0
if [ -t 1 ]; then
  color=1
fi
if [ "${NO_COLOR:-}" != "" ] || [ "${CLICOLOR:-}" = "0" ] || [ "${TERM:-}" = "dumb" ]; then
  color=0
fi
if [ "${FORCE_COLOR:-}" != "" ] || [ "${CLICOLOR_FORCE:-}" != "" ]; then
  color=1
fi

style() {
  if [ "$color" = "1" ]; then
    printf '\033[%sm%s\033[0m' "$1" "$2"
  else
    printf '%s' "$2"
  fi
}

step() {
  printf '\n  %s %s\n' "$(style '1;33' '◇')" "$(style '1' "$1")"
}

ok() {
  printf '  %s %s\n' "$(style '32' '✓')" "$1"
}

warn() {
  printf '  %s %s\n' "$(style '33' '!')" "$1"
}

die() {
  printf '\n  %s %s\n' "$(style '31' '✗')" "$1" >&2
  exit 1
}

run() {
  if [ "$DRY_RUN" = "1" ]; then
    printf '    would run: %s\n' "$*"
    return 0
  fi
  "$@"
}

remove_json_key() {
  file="$1"
  [ -f "$file" ] || return 0
  if [ ! -s "$file" ]; then
    ok "$file is already empty"
    return 0
  fi
  if [ "$DRY_RUN" = "1" ]; then
    printf '    would remove mcpServers.agent-memory from %s\n' "$file"
    return 0
  fi
  if command -v jq >/dev/null 2>&1; then
    tmp="$(mktemp)"
    if jq 'if .mcpServers then del(.mcpServers["agent-memory"]) else . end' "$file" >"$tmp"; then
      mv "$tmp" "$file"
      ok "cleared $file"
    else
      rm -f "$tmp"
      warn "could not parse $file; remove agent-memory manually"
    fi
  else
    warn "jq not found; remove agent-memory from $file manually"
  fi
}

remove_codex_key() {
  file="$1"
  [ -f "$file" ] || return 0
  if [ "$DRY_RUN" = "1" ]; then
    printf '    would remove [mcp_servers.agent-memory] from %s\n' "$file"
    return 0
  fi
  if command -v python3 >/dev/null 2>&1; then
    if python3 - "$file" <<'PY'
import sys
from pathlib import Path

path = Path(sys.argv[1])
lines = path.read_text().splitlines(keepends=True)
result = []
skipping = False
found = False
for line in lines:
    if line.strip() == "[mcp_servers.agent-memory]":
        skipping = True
        found = True
        continue
    if skipping and line.lstrip().startswith("["):
        skipping = False
    if not skipping:
        result.append(line)
if found:
    path.write_text("".join(result))
PY
    then
      ok "cleared $file"
    else
      warn "could not parse $file; remove [mcp_servers.agent-memory] manually"
    fi
  else
    warn "python3 not found; remove [mcp_servers.agent-memory] from $file manually"
  fi
}

remove_opencode_key() {
  file="$1"
  [ -f "$file" ] || return 0
  if [ "$DRY_RUN" = "1" ]; then
    printf '    would remove agent-memory from %s\n' "$file"
    return 0
  fi
  if command -v python3 >/dev/null 2>&1; then
    if python3 - "$file" <<'PY'
import sys
from pathlib import Path

path = Path(sys.argv[1])
text = path.read_text()
needle = '"agent-memory"'
start = text.find(needle)
if start < 0:
    raise SystemExit(0)

open_at = text.find("{", start + len(needle))
if open_at < 0:
    raise SystemExit(1)

# Find the matching closing brace, ignoring strings and comments.
depth = 0
index = open_at
in_string = False
escaped = False
line_comment = False
block_comment = False
while index < len(text):
    char = text[index]
    nxt = text[index + 1] if index + 1 < len(text) else ""
    if line_comment:
        if char == "\n":
            line_comment = False
    elif block_comment:
        if char == "*" and nxt == "/":
            block_comment = False
            index += 1
    elif in_string:
        if escaped:
            escaped = False
        elif char == "\\":
            escaped = True
        elif char == '"':
            in_string = False
    elif char == '"':
        in_string = True
    elif char == "/" and nxt == "/":
        line_comment = True
        index += 1
    elif char == "/" and nxt == "*":
        block_comment = True
        index += 1
    elif char == "{":
        depth += 1
    elif char == "}":
        depth -= 1
        if depth == 0:
            end = index
            break
    index += 1
else:
    raise SystemExit(1)

# Remove the key and its value. Consume a following comma, or the comma
# immediately before the key when it is the last member.
after = end + 1
while after < len(text) and text[after] in " \t\r\n":
    after += 1
if after < len(text) and text[after] == ",":
    after += 1
else:
    before = start - 1
    while before >= 0 and text[before] in " \t\r\n":
        before -= 1
    if before >= 0 and text[before] == ",":
        start = before

path.write_text(text[:start] + text[after:])
PY
    then
      ok "cleared $file"
    else
      warn "could not parse $file; remove agent-memory manually"
    fi
  else
    warn "python3 not found; remove agent-memory from $file manually"
  fi
}

printf '\n'
printf '  %s %s\n' "$(style '1;33' '◆')" "$(style '1' 'agent-memory')"
printf '  %s\n' "$(style '2' 'Uninstall local memory, registrations, and index')"
if [ "$KEEP_DATA" = "1" ]; then
  printf '  %s\n' "$(style '2' 'KEEP_DATA=1: indexed history will be preserved')"
fi

step "Removing MCP registrations"
if command -v claude >/dev/null 2>&1; then
  if ! run claude mcp remove --scope user agent-memory >/dev/null 2>&1; then
    remove_json_key "$HOME/.claude.json"
  fi
else
  remove_json_key "$HOME/.claude.json"
fi

if command -v codex >/dev/null 2>&1; then
  if ! run codex mcp remove agent-memory >/dev/null 2>&1; then
    remove_codex_key "$HOME/.codex/config.toml"
  fi
else
  remove_codex_key "$HOME/.codex/config.toml"
fi

remove_json_key "$HOME/.omp/agent/mcp.json"
remove_json_key "$HOME/.pi/agent/mcp.json"
remove_json_key "$HOME/.gemini/settings.json"
remove_json_key "$HOME/.gemini/config/mcp_config.json"

if [ -f "$HOME/.config/opencode/opencode.jsonc" ]; then
  remove_opencode_key "$HOME/.config/opencode/opencode.jsonc"
elif [ -f "$HOME/.config/opencode/opencode.json" ]; then
  remove_json_key "$HOME/.config/opencode/opencode.json"
fi

step "Removing binary"
if [ -e "$INSTALL_DIR/$BIN" ]; then
  run rm -f "$INSTALL_DIR/$BIN"
  ok "removed $INSTALL_DIR/$BIN"
else
  ok "binary already absent"
fi

step "Removing data"
if [ "$KEEP_DATA" = "1" ]; then
  ok "kept $DATA_HOME"
elif [ -d "$DATA_HOME" ]; then
  run rm -rf "$DATA_HOME"
  ok "removed $DATA_HOME"
else
  ok "data already absent"
fi

printf '\n'
ok "agent-memory is uninstalled"
if [ "$KEEP_DATA" = "1" ]; then
  printf '  %s\n' "$(style '2' "Your index remains at ${DATA_HOME}.")"
fi
printf '\n'
