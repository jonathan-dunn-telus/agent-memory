#!/bin/sh
set -eu

REPO="jonathan-dunn-telus/agent-memory"
BIN="agent-memory"
VERSION="${VERSION:-latest}"
INSTALL_DIR="${INSTALL_DIR:-$HOME/.local/bin}"

case "$(uname -s)" in
  Darwin) os="apple-darwin" ;;
  Linux) os="unknown-linux-gnu" ;;
  *)
    printf '\n  unsupported OS: %s\n' "$(uname -s)" >&2
    printf '  Download a release asset from https://github.com/%s/releases\n' "$REPO" >&2
    exit 1
    ;;
esac

case "$(uname -m)" in
  arm64 | aarch64) arch="aarch64" ;;
  x86_64 | amd64) arch="x86_64" ;;
  *)
    printf '\n  unsupported architecture: %s\n' "$(uname -m)" >&2
    printf '  Download a release asset from https://github.com/%s/releases\n' "$REPO" >&2
    exit 1
    ;;
esac

target="${arch}-${os}"
if [ "$VERSION" = "latest" ]; then
  base="https://github.com/${REPO}/releases/latest/download"
else
  base="https://github.com/${REPO}/releases/download/${VERSION}"
fi
asset="${BIN}-${target}.tar.gz"
url="${base}/${asset}"

# Keep the wizard calm when output is piped or the caller asks for plain text.
color=0
animate=0
if [ -t 1 ]; then
  color=1
  animate=1
fi
if [ "${NO_COLOR:-}" != "" ] || [ "${CLICOLOR:-}" = "0" ] || [ "${TERM:-}" = "dumb" ]; then
  color=0
  animate=0
fi
if [ "${FORCE_COLOR:-}" != "" ] || [ "${CLICOLOR_FORCE:-}" != "" ]; then
  color=1
fi
if [ "${NO_ANIMATION:-}" != "" ] || [ "${CI:-}" != "" ]; then
  animate=0
fi

case "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" in
  *UTF-8* | *utf8* | *UTF8*) unicode=1 ;;
  *) unicode=0 ;;
esac
if [ "$unicode" = "1" ]; then
  brand="◆"
  dot="◇"
  okmark="✓"
  failmark="✗"
else
  brand="*"
  dot=">"
  okmark="+"
  failmark="x"
fi

style() {
  if [ "$color" = "1" ]; then
    printf '\033[%sm%s\033[0m' "$1" "$2"
  else
    printf '%s' "$2"
  fi
}

step() {
  printf '\n  %s %s\n' "$(style '1;36' "$dot")" "$(style '1' "$1")"
}

detail() {
  printf '    %s\n' "$(style '2' "$1")"
}

ok() {
  printf '  %s %s\n' "$(style '32' "$okmark")" "$1"
}

die() {
  printf '\n  %s %s\n' "$(style '31' "$failmark")" "$1" >&2
  shift
  for line in "$@"; do
    printf '    %s\n' "$line" >&2
  done
  exit 1
}

# Run a command behind a braille spinner on TTYs. The command's own output is
# left alone; the callers pass quiet commands.
run_spinner() {
  label="$1"
  shift
  if [ "$animate" != "1" ]; then
    "$@"
    return $?
  fi

  "$@" &
  pid=$!
  index=0
  while kill -0 "$pid" 2>/dev/null; do
    case "$index" in
      0) frame="⠋" ;;
      1) frame="⠙" ;;
      2) frame="⠹" ;;
      3) frame="⠸" ;;
      4) frame="⠼" ;;
      5) frame="⠴" ;;
      6) frame="⠦" ;;
      7) frame="⠧" ;;
      8) frame="⠇" ;;
      *) frame="⠏" ;;
    esac
    printf '\r\033[2K  %s %s' "$(style '36' "$frame")" "$label"
    index=$((index + 1))
    if [ "$index" -ge 10 ]; then
      index=0
    fi
    sleep 0.08 2>/dev/null || sleep 1
  done
  if wait "$pid"; then
    status=0
  else
    status=$?
  fi
  printf '\r\033[2K'
  return "$status"
}

printf '\n'
printf '  %s %s\n' "$(style '1;36' "$brand")" "$(style '1' 'agent-memory')"
printf '  %s\n' "$(style '2' 'Local memory for coding agents')"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM

step "Downloading agent-memory"
detail "${target} · ${VERSION}"
if ! run_spinner "Fetching ${asset}" curl -fsSL "$url" -o "${tmp}/${asset}"; then
  die "Download failed" "URL: ${url}" "Check https://github.com/${REPO}/releases"
fi
ok "Downloaded ${asset}"

if ! tar -xzf "${tmp}/${asset}" -C "$tmp"; then
  die "Could not extract ${asset}"
fi

step "Installing"
mkdir -p "$INSTALL_DIR" || die "Cannot create ${INSTALL_DIR}"
if ! install -m 755 "${tmp}/${BIN}" "${INSTALL_DIR}/${BIN}"; then
  die "Cannot write ${INSTALL_DIR}/${BIN}"
fi
ok "Installed to ${INSTALL_DIR}/${BIN}"

if [ "${SETUP:-1}" = "0" ]; then
  step "Setup skipped"
  detail "Run ${INSTALL_DIR}/${BIN} install when you are ready."
  printf '\n'
  exit 0
fi

step "Setting up"
detail "Detecting harnesses, registering MCP, and importing history"
if ! "${INSTALL_DIR}/${BIN}" install --quiet; then
  die "Setup failed" "Retry with: ${INSTALL_DIR}/${BIN} install"
fi

printf '\n'
printf '  %s %s\n' "$(style '1;32' "$okmark")" "$(style '1' 'Ready')"
printf '  %s\n' "$(style '2' 'Open a new agent session and ask it to search your past sessions.')"

case ":${PATH}:" in
  *":${INSTALL_DIR}:"*) ;;
  *)
    printf '\n  %s\n' "$(style '33' "! ${INSTALL_DIR} is not on PATH")"
    printf '    %s\n' "export PATH=\"${INSTALL_DIR}:\$PATH\""
    ;;
esac
